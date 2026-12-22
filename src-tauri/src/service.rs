//! Application service: wires the engine, settings, token storage and the
//! Tauri app together. Registered as Tauri state and used by commands and
//! the tray menu.
//!
//! Two background tasks run for the lifetime of the app:
//! - the **engine loop** ticks [`SyncEngine`] every second and executes
//!   commands sent to it (stop/resume/refresh), so that all Toggl state
//!   changes are serialized;
//! - the **UI loop** computes the [`TimerViewModel`] every second (and
//!   immediately on any state change), emits it to the webviews and updates
//!   the tray title. It never waits for network requests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::NaiveDate;
use chrono_tz::Tz;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_clipboard_manager::ClipboardExt as _;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::MissedTickBehavior;

use crate::clock::{Clock, SystemClock};
use crate::engine::calendar::local_date;
use crate::engine::{
    compute, day_summary, ControlError, DaySummary, EngineSnapshot, PollConfig, RefreshOutcome,
    SyncEngine, TimerStatus, TimerViewModel,
};
use crate::error::AppError;
use crate::settings::persistence::SettingsRepository;
use crate::settings::secrets::{KeychainStore, SecretStore};
use crate::settings::{system_time_zone, Settings, WeeklyTargets};
use crate::toggl::{Account, TogglClient, TogglError};
use crate::{tray, windows};

/// Event carrying a [`TimerViewModel`], emitted every second.
pub const TIMER_STATE_EVENT: &str = "timer-state";
/// Event carrying the new [`Settings`] after they change.
pub const SETTINGS_CHANGED_EVENT: &str = "settings-changed";
/// Event carrying whether the day summary is open (`bool`).
pub const SUMMARY_VISIBILITY_EVENT: &str = "summary-visibility";

const TICK: Duration = Duration::from_secs(1);
const COMMAND_QUEUE: usize = 16;
/// How long the Keychain may take before the UI says it is being waited for.
const KEYCHAIN_GRACE: Duration = Duration::from_secs(3);

type Reply<T> = oneshot::Sender<T>;

enum EngineCommand {
    Refresh(Reply<Result<RefreshOutcome, TogglError>>),
    /// `Some(targets)` completes the day (see `SyncEngine::stop_timer`).
    Stop(Option<WeeklyTargets>, Reply<Result<(), ControlError>>),
    Resume(Reply<Result<(), ControlError>>),
    TokenChanged(Option<i64>),
    TimeZoneChanged(Tz),
}

/// State of the day summary shown in the floating window.
#[derive(Debug, Default)]
struct SummaryState {
    open: bool,
    /// How far the window was moved to keep the open summary on screen;
    /// undone when the summary closes.
    shift: (i32, i32),
    /// The day for which the summary was already opened automatically.
    auto_shown_for: Option<NaiveDate>,
}

/// Settings plus account details, as shown in the settings window.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub settings: Settings,
    pub account: Option<Account>,
    pub has_token: bool,
    pub system_timezone: String,
}

pub struct AppService {
    clock: Arc<dyn Clock>,
    client: Arc<TogglClient>,
    commands: mpsc::Sender<EngineCommand>,
    snapshot: watch::Receiver<EngineSnapshot>,
    settings: watch::Sender<Settings>,
    repository: SettingsRepository,
    secrets: Arc<dyn SecretStore>,
    /// Serializes settings writes (window toggles and the settings window).
    settings_write: Mutex<()>,
    summary: Mutex<SummaryState>,
}

impl AppService {
    /// Loads settings and starts the background tasks. The token is loaded
    /// in the background (see [`load_token_in_background`]).
    pub fn start(app: &AppHandle) -> Result<Self, AppError> {
        let repository = SettingsRepository::open(app)?;
        let settings = repository.load_settings();
        let account = repository.load_account();
        let secrets: Arc<dyn SecretStore> =
            Arc::new(KeychainStore::new(app.config().identifier.clone()));

        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let client = Arc::new(TogglClient::new(clock.clone())?);

        let workspace_id = account.map(|a| a.workspace_id);
        let engine = SyncEngine::new(
            client.clone(),
            clock.clone(),
            PollConfig::default(),
            settings.time_zone(),
            workspace_id,
        );
        let snapshot = engine.subscribe();
        let (settings_tx, settings_rx) = watch::channel(settings);
        let (commands, command_rx) = mpsc::channel(COMMAND_QUEUE);

        tauri::async_runtime::spawn(run_engine(engine, command_rx));
        load_token_in_background(
            secrets.clone(),
            client.clone(),
            commands.clone(),
            workspace_id,
        );
        tauri::async_runtime::spawn(run_ui(
            app.clone(),
            clock.clone(),
            snapshot.clone(),
            settings_rx,
        ));

        Ok(Self {
            clock,
            client,
            commands,
            snapshot,
            settings: settings_tx,
            repository,
            secrets,
            settings_write: Mutex::new(()),
            summary: Mutex::new(SummaryState::default()),
        })
    }

    pub fn view_model(&self) -> TimerViewModel {
        view_model(
            &self.snapshot.borrow(),
            &self.settings.borrow(),
            self.clock.as_ref(),
        )
    }

    pub fn day_summary(&self) -> DaySummary {
        let settings = self.settings.borrow();
        day_summary(
            self.snapshot.borrow().day.as_ref(),
            self.clock.now(),
            settings.time_zone(),
        )
    }

    pub fn is_summary_open(&self) -> bool {
        self.lock_summary().open
    }

    /// Opens the day summary in the floating window (showing the window if
    /// needed). The view then asks for a taller window via
    /// [`Self::fit_timer_window`].
    ///
    /// The summary lock is never held during window operations: on macOS
    /// they wait for the main thread, which may itself wait for the lock.
    pub fn show_summary(&self, app: &AppHandle) -> Result<(), AppError> {
        if !windows::is_timer_window_visible(app) {
            self.set_timer_window_visible(app, true)?;
        }
        let was_open = std::mem::replace(&mut self.lock_summary().open, true);
        if !was_open {
            app.emit(SUMMARY_VISIBILITY_EVENT, true)?;
        }
        Ok(())
    }

    /// Returns the floating window to the timer view.
    pub fn close_summary(&self, app: &AppHandle) -> Result<(), AppError> {
        let was_open = std::mem::replace(&mut self.lock_summary().open, false);
        if was_open {
            app.emit(SUMMARY_VISIBILITY_EVENT, false)?;
        }
        Ok(())
    }

    /// Resizes the floating window to the height its content needs. While
    /// the summary is open the window is kept on screen; afterwards it
    /// returns to where it was.
    pub fn fit_timer_window(&self, app: &AppHandle, height: f64) -> Result<(), AppError> {
        let (open, shift) = {
            let summary = self.lock_summary();
            (summary.open, summary.shift)
        };
        let shift = windows::fit_timer_window(app, height, open, shift)?;
        self.lock_summary().shift = shift;
        Ok(())
    }

    /// Stops the timer (if running), completing the day to a full half hour
    /// when that is near, and opens the day summary.
    pub async fn finish_day(&self, app: &AppHandle) -> Result<(), AppError> {
        let targets = self.settings.borrow().daily_targets;
        let stopped = self
            .request(|reply| EngineCommand::Stop(Some(targets), reply))
            .await
            .and_then(|result| result.map_err(AppError::from));
        match stopped {
            Ok(()) | Err(AppError::Control(ControlError::NotRunning)) => {}
            Err(err) => return Err(err),
        }
        self.show_summary(app)
    }

    pub fn copy_to_clipboard(&self, app: &AppHandle, text: String) -> Result<(), AppError> {
        app.clipboard()
            .write_text(text)
            .map_err(|err| AppError::Clipboard(err.to_string()))
    }

    /// Called by the UI loop: opens the summary once a day when the target
    /// is reached.
    fn update_summary(&self, app: &AppHandle, vm: &TimerViewModel, settings: &Settings) {
        let today = local_date(self.clock.now(), settings.time_zone());
        let (open, auto_show) = {
            let mut summary = self.lock_summary();
            let reached = vm.status == TimerStatus::Done && vm.target_secs > 0;
            let auto_show = reached && summary.auto_shown_for != Some(today);
            if auto_show {
                summary.auto_shown_for = Some(today);
            }
            (summary.open, auto_show)
        };
        if auto_show && settings.auto_show_summary && !open {
            log::info!("daily target reached; opening the day summary");
            if let Err(err) = self.show_summary(app) {
                log::warn!("could not open the day summary: {err}");
            }
        }
    }

    fn lock_summary(&self) -> std::sync::MutexGuard<'_, SummaryState> {
        self.summary.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn settings(&self) -> Settings {
        self.settings.borrow().clone()
    }

    pub fn settings_view(&self) -> SettingsView {
        SettingsView {
            settings: self.settings(),
            account: self.repository.load_account(),
            has_token: self.client.has_token(),
            system_timezone: system_time_zone().name().to_owned(),
        }
    }

    /// Validates, persists and applies new settings.
    pub fn save_settings(&self, app: &AppHandle, new: Settings) -> Result<Settings, AppError> {
        new.validate()?;
        let _guard = self
            .settings_write
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let old = self.settings();
        if new.autostart != old.autostart {
            apply_autostart(app, new.autostart)?;
        }
        if new.timer_window_visible != old.timer_window_visible {
            if !new.timer_window_visible {
                // The window is destroyed: start with the timer view and
                // let window-state save the position from before the shift.
                self.close_summary(app)?;
                let shift = std::mem::take(&mut self.lock_summary().shift);
                windows::move_timer_window(app, (-shift.0, -shift.1))?;
            }
            windows::set_timer_window_visible(app, new.timer_window_visible)?;
        }
        if new.theme != old.theme {
            windows::apply_theme(app, new.theme);
        }
        self.repository.save_settings(&new)?;
        if new.time_zone() != old.time_zone() {
            self.send(EngineCommand::TimeZoneChanged(new.time_zone()));
        }
        self.settings.send_replace(new.clone());
        app.emit(SETTINGS_CHANGED_EVENT, &new)?;
        Ok(new)
    }

    pub fn set_timer_window_visible(&self, app: &AppHandle, visible: bool) -> Result<(), AppError> {
        let settings = Settings {
            timer_window_visible: visible,
            ..self.settings()
        };
        self.save_settings(app, settings).map(drop)
    }

    pub fn toggle_timer_window(&self, app: &AppHandle) -> Result<(), AppError> {
        self.set_timer_window_visible(app, !windows::is_timer_window_visible(app))
    }

    /// Makes sure the OS login item matches the saved setting.
    pub fn reconcile_autostart(&self, app: &AppHandle) {
        let wanted = self.settings().autostart;
        let actual = app.autolaunch().is_enabled().unwrap_or(!wanted);
        if wanted != actual {
            if let Err(err) = apply_autostart(app, wanted) {
                log::warn!("could not reconcile autostart: {err}");
            }
        }
    }

    /// Validates the token against Toggl, uses it and stores it in the Keychain.
    pub async fn set_api_token(&self, token: String) -> Result<Account, AppError> {
        let token = token.trim().to_owned();
        if token.is_empty() {
            return Err(AppError::EmptyToken);
        }
        let account = self.client.verify_token(&token).await?;
        // Take the token into use before saving it: the Keychain may stop to
        // ask the user, and the app should work meanwhile.
        self.client.set_token(Some(token.clone()));
        self.send(EngineCommand::TokenChanged(Some(account.workspace_id)));
        let secrets = self.secrets.clone();
        tauri::async_runtime::spawn_blocking(move || secrets.save_token(&token)).await??;
        self.repository.save_account(Some(&account))?;
        Ok(account)
    }

    /// Removes the token from the Keychain.
    pub fn clear_api_token(&self) -> Result<(), AppError> {
        self.secrets.delete_token()?;
        self.repository.save_account(None)?;
        self.client.set_token(None);
        self.send(EngineCommand::TokenChanged(None));
        Ok(())
    }

    /// Checks the stored token against Toggl and refreshes the cached account.
    pub async fn test_connection(&self) -> Result<Account, AppError> {
        let account = self.client.account().await?;
        self.repository.save_account(Some(&account))?;
        Ok(account)
    }

    pub async fn refresh(&self) -> Result<RefreshOutcome, AppError> {
        Ok(self.request(EngineCommand::Refresh).await??)
    }

    /// Pauses: stops the timer now, without rounding.
    pub async fn stop_timer(&self) -> Result<(), AppError> {
        Ok(self
            .request(|reply| EngineCommand::Stop(None, reply))
            .await??)
    }

    pub async fn resume_timer(&self) -> Result<(), AppError> {
        Ok(self.request(EngineCommand::Resume).await??)
    }

    /// Stops the timer if it runs, otherwise resumes work.
    pub async fn toggle_timer(&self) -> Result<(), AppError> {
        if self.view_model().running {
            self.stop_timer().await
        } else {
            self.resume_timer().await
        }
    }

    async fn request<T>(
        &self,
        command: impl FnOnce(Reply<T>) -> EngineCommand,
    ) -> Result<T, AppError> {
        let (reply, response) = oneshot::channel();
        self.commands
            .send(command(reply))
            .await
            .map_err(|_| AppError::EngineStopped)?;
        response.await.map_err(|_| AppError::EngineStopped)
    }

    fn send(&self, command: EngineCommand) {
        if self.commands.try_send(command).is_err() {
            log::error!("engine command queue is full or closed");
        }
    }
}

fn apply_autostart(app: &AppHandle, enabled: bool) -> Result<(), AppError> {
    let launcher = app.autolaunch();
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    result.map_err(|err| AppError::Autostart(err.to_string()))
}

fn view_model(snapshot: &EngineSnapshot, settings: &Settings, clock: &dyn Clock) -> TimerViewModel {
    compute(
        snapshot.day.as_ref(),
        &snapshot.sync,
        clock.now(),
        settings.time_zone(),
        &settings.daily_targets,
    )
}

/// Reads the token from the Keychain on its own thread and hands it to the
/// engine.
///
/// The read blocks for as long as macOS shows its "wants to use your
/// confidential information" prompt, which it does when the app's signature
/// is not the one that saved the token (every rebuild of an ad-hoc signed
/// app). On the main thread that would stop the app before it has a menu bar
/// item or a window.
fn load_token_in_background(
    secrets: Arc<dyn SecretStore>,
    client: Arc<TogglClient>,
    commands: mpsc::Sender<EngineCommand>,
    workspace_id: Option<i64>,
) {
    std::thread::spawn(move || {
        match secrets.load_token() {
            // A token saved in the settings in the meantime is newer.
            Ok(_) if client.has_token() => return,
            Ok(token) => client.set_token(token),
            Err(err) => log::error!("could not read API token: {err}"),
        }
        if commands
            .blocking_send(EngineCommand::TokenChanged(workspace_id))
            .is_err()
        {
            log::error!("engine stopped before the API token was read");
        }
    });
}

async fn run_engine(mut engine: SyncEngine, mut commands: mpsc::Receiver<EngineCommand>) {
    // Nothing is synced before the first `TokenChanged`, i.e. before the
    // Keychain has answered.
    let mut token_known = false;
    let keychain_grace = tokio::time::sleep(KEYCHAIN_GRACE);
    tokio::pin!(keychain_grace);
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = ticker.tick(), if token_known => engine.tick().await,
            () = &mut keychain_grace, if !token_known && !keychain_grace.is_elapsed() => {
                log::warn!("still waiting for the Keychain to return the API token");
                engine.keychain_pending();
            }
            command = commands.recv() => match command {
                None => break,
                Some(EngineCommand::Refresh(reply)) => {
                    let _ = reply.send(engine.refresh_now().await);
                }
                Some(EngineCommand::Stop(targets, reply)) => {
                    let _ = reply.send(engine.stop_timer(targets.as_ref()).await);
                }
                Some(EngineCommand::Resume(reply)) => {
                    let _ = reply.send(engine.resume_timer().await);
                }
                Some(EngineCommand::TokenChanged(workspace_id)) => {
                    token_known = true;
                    engine.token_changed(workspace_id);
                    engine.tick().await;
                }
                Some(EngineCommand::TimeZoneChanged(tz)) => engine.set_time_zone(tz),
            },
        }
    }
}

async fn run_ui(
    app: AppHandle,
    clock: Arc<dyn Clock>,
    mut snapshot: watch::Receiver<EngineSnapshot>,
    mut settings: watch::Receiver<Settings>,
) {
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = ticker.tick() => {}
            changed = snapshot.changed() => if changed.is_err() { break },
            changed = settings.changed() => if changed.is_err() { break },
        }
        let settings = settings.borrow_and_update().clone();
        let vm = view_model(&snapshot.borrow_and_update(), &settings, clock.as_ref());

        if let Err(err) = app.emit(TIMER_STATE_EVENT, &vm) {
            log::warn!("could not emit timer state: {err}");
        }
        if let Some(tray_icon) = app.tray_by_id(tray::TRAY_ID) {
            let title = tray::format_title(&vm, settings.show_seconds);
            if let Err(err) = tray_icon.set_title(Some(title)) {
                log::warn!("could not update tray title: {err}");
            }
        }
        if let Some(menu) = app.try_state::<tray::TrayMenu>() {
            menu.update(vm.running, windows::is_timer_window_visible(&app));
        }
        if let Some(service) = app.try_state::<AppService>() {
            service.update_summary(&app, &vm, &settings);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc as std_mpsc;

    use super::*;
    use crate::engine::SyncWarning;
    use crate::settings::secrets::SecretError;

    /// Blocks like the Keychain does while macOS asks the user for access.
    struct PromptingStore(Mutex<std_mpsc::Receiver<Option<String>>>);

    impl SecretStore for PromptingStore {
        fn load_token(&self) -> Result<Option<String>, SecretError> {
            let answer = self.0.lock().expect("lock").recv();
            Ok(answer.expect("answer"))
        }
        fn save_token(&self, _: &str) -> Result<(), SecretError> {
            Ok(())
        }
        fn delete_token(&self) -> Result<(), SecretError> {
            Ok(())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn keychain_prompt_does_not_block_startup() {
        let (answer, prompt) = std_mpsc::channel();
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let client = Arc::new(TogglClient::new(clock.clone()).expect("client"));
        let engine = SyncEngine::new(
            client.clone(),
            clock,
            PollConfig::default(),
            chrono_tz::Europe::Helsinki,
            None,
        );
        let mut snapshot = engine.subscribe();
        let (commands, command_rx) = mpsc::channel(COMMAND_QUEUE);
        tokio::spawn(run_engine(engine, command_rx));
        load_token_in_background(
            Arc::new(PromptingStore(Mutex::new(prompt))),
            client.clone(),
            commands.clone(),
            None,
        );

        // Unanswered: the engine runs and says what it is waiting for.
        snapshot.changed().await.expect("engine");
        let warning = snapshot.borrow_and_update().sync.warning;
        assert_eq!(warning, SyncWarning::KeychainPending);

        // Answered (here: nothing stored): normal operation starts.
        answer.send(None).expect("send");
        snapshot
            .wait_for(|s| s.sync.warning == SyncWarning::NoToken)
            .await
            .expect("engine");
        assert!(!client.has_token());
    }
}

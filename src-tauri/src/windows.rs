//! The floating timer window and the settings window.

use crate::settings::Theme;
use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

pub const TIMER_WINDOW: &str = "timer";
pub const SETTINGS_WINDOW: &str = "settings";

pub fn timer_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(TIMER_WINDOW)
}

pub fn is_timer_window_visible(app: &AppHandle) -> bool {
    timer_window(app)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

/// Shows or hides the floating window. When shown, the window is moved to
/// the primary display if its saved position is on a disconnected display.
///
/// A hidden window is destroyed rather than hidden, and created again (from
/// the `timer` entry of `tauri.conf.json`) when shown. On macOS a hidden,
/// transparent always-on-top window could still be left on screen invisibly
/// and swallow clicks meant for the apps below it; a window that does not
/// exist cannot. `tauri-plugin-window-state` restores the position and size
/// of the new window.
pub fn set_timer_window_visible(app: &AppHandle, visible: bool) -> tauri::Result<()> {
    if visible {
        let window = match timer_window(app) {
            Some(window) => window,
            None => create_timer_window(app)?,
        };
        ensure_on_screen(&window)?;
        window.show()?;
    } else if let Some(window) = timer_window(app) {
        window.destroy()?;
    }
    Ok(())
}

fn create_timer_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == TIMER_WINDOW)
        .ok_or(tauri::Error::WindowNotFound)?;
    WebviewWindowBuilder::from_config(app, config)?.build()
}

/// Opens the settings window, or focuses it if already open.
pub fn open_settings_window(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(SETTINGS_WINDOW) {
        window.unminimize()?;
        window.show()?;
        return window.set_focus();
    }
    // The Angular app picks the view from the window label.
    let window =
        WebviewWindowBuilder::new(app, SETTINGS_WINDOW, WebviewUrl::App("index.html".into()))
            .title("Työaikalaskuri – Asetukset")
            .inner_size(480.0, 640.0)
            .min_inner_size(400.0, 480.0)
            .center()
            .build()?;
    window.set_focus()
}

/// Logical width of the floating window. The window is not resizable by
/// hand: its height follows the content (see [`fit_timer_window`]).
pub const TIMER_WIDTH: f64 = 324.0;
const TIMER_MIN_HEIGHT: f64 = 80.0;
/// Taller content (a long task list) scrolls inside the window.
pub const TIMER_MAX_HEIGHT: f64 = 600.0;

/// Clamps the height requested by the view to sane limits.
fn clamp_height(height: f64) -> f64 {
    if height.is_finite() {
        height.clamp(TIMER_MIN_HEIGHT, TIMER_MAX_HEIGHT)
    } else {
        TIMER_MIN_HEIGHT
    }
}

/// Resizes the floating window to the logical `height` its content needs.
///
/// `shift` is how far the window has been moved so far to keep it on screen
/// while it was tall. With `keep_on_screen` the window is moved further
/// left/up if it would extend past the screen edge; without it, an earlier
/// shift is undone. Returns the new total shift.
pub fn fit_timer_window(
    app: &AppHandle,
    height: f64,
    keep_on_screen: bool,
    shift: (i32, i32),
) -> tauri::Result<(i32, i32)> {
    let Some(window) = timer_window(app) else {
        return Ok(shift);
    };
    let size = LogicalSize::new(TIMER_WIDTH, clamp_height(height))
        .to_physical::<u32>(window.scale_factor()?);
    if window.inner_size()? != size {
        window.set_size(size)?;
    }
    let position = window.outer_position()?;
    let (dx, dy) = if keep_on_screen {
        match window.current_monitor()? {
            Some(monitor) => {
                let area = monitor.work_area();
                fit_shift(position, size, area.position, area.size)
            }
            None => (0, 0),
        }
    } else {
        (-shift.0, -shift.1)
    };
    if (dx, dy) != (0, 0) {
        window.set_position(PhysicalPosition::new(position.x + dx, position.y + dy))?;
    }
    Ok((shift.0 + dx, shift.1 + dy))
}

/// Moves the floating window by `(dx, dy)` physical pixels.
pub fn move_timer_window(app: &AppHandle, (dx, dy): (i32, i32)) -> tauri::Result<()> {
    if (dx, dy) == (0, 0) {
        return Ok(());
    }
    if let Some(window) = timer_window(app) {
        let position = window.outer_position()?;
        window.set_position(PhysicalPosition::new(position.x + dx, position.y + dy))?;
    }
    Ok(())
}

/// Applies the color theme to all windows (on macOS the app appearance,
/// which the web views follow via `prefers-color-scheme`).
pub fn apply_theme(app: &AppHandle, theme: Theme) {
    app.set_theme(match theme {
        Theme::System => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    });
}

/// How far to move a window left/up so that its right and bottom edges stay
/// within `area`, without pushing its top-left corner out of it.
fn fit_shift(
    pos: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    area_pos: PhysicalPosition<i32>,
    area_size: PhysicalSize<u32>,
) -> (i32, i32) {
    let axis = |pos: i32, len: u32, start: i32, area_len: u32| {
        let overflow = i64::from(pos) + i64::from(len) - (i64::from(start) + i64::from(area_len));
        let room = i64::from(pos) - i64::from(start);
        let shift = overflow.min(room).max(0);
        -i32::try_from(shift).unwrap_or(0)
    };
    (
        axis(pos.x, size.width, area_pos.x, area_size.width),
        axis(pos.y, size.height, area_pos.y, area_size.height),
    )
}

/// Centers the window if it does not overlap any connected monitor.
fn ensure_on_screen(window: &WebviewWindow) -> tauri::Result<()> {
    let position = window.outer_position()?;
    let size = window.outer_size()?;
    let visible = window
        .available_monitors()?
        .iter()
        .any(|m| overlaps(position, size, *m.position(), *m.size()));
    if !visible {
        log::info!("timer window is off-screen; moving it to the primary display");
        window.center()?;
    }
    Ok(())
}

fn overlaps(
    a_pos: PhysicalPosition<i32>,
    a_size: PhysicalSize<u32>,
    b_pos: PhysicalPosition<i32>,
    b_size: PhysicalSize<u32>,
) -> bool {
    let right =
        |p: PhysicalPosition<i32>, s: PhysicalSize<u32>| i64::from(p.x) + i64::from(s.width);
    let bottom =
        |p: PhysicalPosition<i32>, s: PhysicalSize<u32>| i64::from(p.y) + i64::from(s.height);
    i64::from(a_pos.x) < right(b_pos, b_size)
        && i64::from(b_pos.x) < right(a_pos, a_size)
        && i64::from(a_pos.y) < bottom(b_pos, b_size)
        && i64::from(b_pos.y) < bottom(a_pos, a_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_overlap_with_monitor() {
        let monitor = (PhysicalPosition::new(0, 0), PhysicalSize::new(1920, 1080));
        let window = PhysicalSize::new(260, 120);
        assert!(overlaps(
            PhysicalPosition::new(100, 100),
            window,
            monitor.0,
            monitor.1
        ));
        assert!(!overlaps(
            PhysicalPosition::new(2500, 100),
            window,
            monitor.0,
            monitor.1
        ));
        assert!(overlaps(
            PhysicalPosition::new(-200, 100),
            window,
            monitor.0,
            monitor.1
        ));
    }

    #[test]
    fn requested_height_is_clamped() {
        assert_eq!(clamp_height(150.0), 150.0);
        assert_eq!(clamp_height(10.0), TIMER_MIN_HEIGHT);
        assert_eq!(clamp_height(5000.0), TIMER_MAX_HEIGHT);
        assert_eq!(clamp_height(f64::NAN), TIMER_MIN_HEIGHT);
    }

    #[test]
    fn expanded_window_is_moved_back_on_screen() {
        let area = (PhysicalPosition::new(0, 25), PhysicalSize::new(1920, 1055));
        let size = PhysicalSize::new(680, 800);
        // Fits: no shift.
        assert_eq!(
            fit_shift(PhysicalPosition::new(100, 100), size, area.0, area.1),
            (0, 0)
        );
        // Near the bottom right corner: moved left and up.
        assert_eq!(
            fit_shift(PhysicalPosition::new(1500, 900), size, area.0, area.1),
            (-260, -620)
        );
        // Taller than the area: the top edge stays visible.
        assert_eq!(
            fit_shift(
                PhysicalPosition::new(0, 225),
                PhysicalSize::new(100, 2000),
                area.0,
                area.1
            ),
            (0, -200)
        );
    }
}

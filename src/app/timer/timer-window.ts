import {
  ChangeDetectionStrategy,
  Component,
  ElementRef,
  afterEveryRender,
  computed,
  effect,
  inject,
  signal,
  viewChild,
} from '@angular/core';

import { Icon } from '../core/icon';
import type { DaySummary } from '../core/models';
import { SettingsService } from '../core/settings.service';
import { SummaryStateService } from '../core/summary-state.service';
import { TauriCommands, toAppError } from '../core/tauri-commands';
import { isTauri } from '../core/tauri-env';
import { TimerStateService } from '../core/timer-state.service';
import { DaySummaryPanel } from '../summary/day-summary';
import { formatHours } from '../summary/summary-view';
import { toTimerView } from './timer-view';

const ERROR_VISIBLE_MS = 5000;

/**
 * The always-on-top window: the remaining working time, and below it the
 * day's tasks when the summary is open. The window has a fixed width and
 * its height follows the content: after every render the content height
 * is measured and sent to the backend, which resizes the window.
 */
@Component({
  selector: 'app-timer-window',
  imports: [DaySummaryPanel, Icon],
  templateUrl: './timer-window.html',
  styleUrl: './timer-window.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: {
    '[style.--surface-alpha]': 'surfaceAlpha()',
    '(document:keydown.escape)': 'closeSummary()',
  },
})
export class TimerWindow {
  private readonly commands = inject(TauriCommands);
  private readonly timerState = inject(TimerStateService);
  private readonly settings = inject(SettingsService);
  protected readonly summaryOpen = inject(SummaryStateService).open;

  protected readonly view = computed(() => {
    const vm = this.timerState.current();
    return vm ? toTimerView(vm) : null;
  });
  protected readonly summary = signal<DaySummary | null>(null);
  /** Booked total for the toggle, e.g. `4,0 h`. */
  protected readonly bookedTotal = computed(() => {
    const summary = this.summary();
    return summary && summary.bookedMinutes > 0 ? `${formatHours(summary.bookedMinutes)} h` : null;
  });
  protected readonly surfaceAlpha = computed(
    () => (this.settings.current()?.windowOpacity ?? 100) / 100,
  );
  protected readonly pending = signal(false);
  protected readonly error = signal<string | null>(null);
  protected readonly Math = Math;

  private readonly card = viewChild.required<ElementRef<HTMLElement>>('card');
  private errorTimer: ReturnType<typeof setTimeout> | undefined;
  private loadSeq = 0;
  private fittedHeight = 0;

  constructor() {
    // The summary changes with every timer-state update (once per second):
    // the running entry and new syncs change the numbers.
    effect(() => {
      this.timerState.current();
      void this.loadSummary();
    });
    afterEveryRender({ read: () => this.fitWindow() });
  }

  protected async toggleTimer(): Promise<void> {
    const view = this.view();
    if (!view || this.pending()) {
      return;
    }
    await this.run(() => (view.running ? this.commands.stopTimer() : this.commands.resumeTimer()));
  }

  protected async finishDay(): Promise<void> {
    if (!this.pending()) {
      await this.run(() => this.commands.finishDay());
    }
  }

  protected toggleSummary(): void {
    void (this.summaryOpen() ? this.commands.closeSummary() : this.commands.showSummary());
  }

  protected closeSummary(): void {
    if (this.summaryOpen()) {
      void this.commands.closeSummary();
    }
  }

  protected openSettings(): void {
    void this.commands.openSettings();
  }

  protected showError(message: string | null): void {
    clearTimeout(this.errorTimer);
    this.error.set(message);
    if (message) {
      this.errorTimer = setTimeout(() => this.error.set(null), ERROR_VISIBLE_MS);
    }
  }

  private async run(action: () => Promise<void>): Promise<void> {
    this.pending.set(true);
    try {
      await action();
      this.showError(null);
    } catch (err) {
      this.showError(toAppError(err).message);
    } finally {
      this.pending.set(false);
    }
  }

  private async loadSummary(): Promise<void> {
    if (!isTauri()) {
      return;
    }
    const seq = ++this.loadSeq;
    try {
      const summary = await this.commands.getDaySummary();
      if (seq === this.loadSeq) {
        this.summary.set(summary);
      }
    } catch (err) {
      this.showError(toAppError(err).message);
    }
  }

  /**
   * Asks for a window as tall as the content. The result must not depend
   * on the current window height: while the window is shorter than the
   * content, the card is clipped and the task list scrolls. So the sections
   * (which never shrink) are summed and the scrolled-away part of the list
   * is added back.
   */
  private fitWindow(): void {
    const card = this.card().nativeElement;
    const host = card.parentElement;
    if (!host || !isTauri()) {
      return;
    }
    const style = getComputedStyle(host);
    const padding = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
    const border = card.offsetHeight - card.clientHeight;
    const sections = [...card.children].reduce(
      (sum, child) => sum + child.getBoundingClientRect().height,
      0,
    );
    const list = card.querySelector<HTMLElement>('[data-scroll]');
    const hidden = list ? list.scrollHeight - list.clientHeight : 0;
    const height = Math.ceil(sections + hidden + border + padding);
    if (height !== this.fittedHeight) {
      this.fittedHeight = height;
      this.commands.fitTimerWindow(height).catch((err: unknown) => {
        this.fittedHeight = 0;
        console.warn('could not resize the window', err);
      });
    }
  }
}

import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  input,
  output,
  signal,
} from '@angular/core';

import { Icon } from '../core/icon';
import type { DaySummary } from '../core/models';
import { SummaryStateService } from '../core/summary-state.service';
import { TauriCommands, toAppError } from '../core/tauri-commands';
import { toSummaryView, type SummaryRow } from './summary-view';

const FLASH_MS = 1200;

/**
 * The day's tasks rounded to half hours, shown below the timer when the
 * summary is open. Clicking a row copies its description for the timesheet.
 */
@Component({
  selector: 'app-day-summary',
  imports: [Icon],
  templateUrl: './day-summary.html',
  styleUrl: './day-summary.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DaySummaryPanel {
  private readonly commands = inject(TauriCommands);
  private readonly summaryState = inject(SummaryStateService);

  readonly summary = input<DaySummary | null>(null);
  /** User-facing error message, e.g. when copying fails. */
  readonly failed = output<string>();

  protected readonly view = computed(() => {
    const summary = this.summary();
    return summary ? toSummaryView(summary) : null;
  });
  protected readonly copied = this.summaryState.copied;
  protected readonly copiedCount = computed(() => {
    const copied = this.copied();
    return this.view()?.rows.filter((row) => copied.has(row.key)).length ?? 0;
  });
  /** Key of the row that was just copied. */
  protected readonly flash = signal<string | null>(null);
  protected readonly announcement = signal('');
  private flashTimer: ReturnType<typeof setTimeout> | undefined;

  protected async copy(row: SummaryRow): Promise<void> {
    try {
      await this.commands.copyToClipboard(row.copyText);
    } catch (err) {
      this.failed.emit(toAppError(err).message);
      return;
    }
    this.summaryState.markCopied(row.key);
    clearTimeout(this.flashTimer);
    this.flash.set(row.key);
    this.announcement.set(`Kopioitu: ${row.title}`);
    this.flashTimer = setTimeout(() => this.flash.set(null), FLASH_MS);
  }
}

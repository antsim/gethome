import { formatDuration } from '../core/format';
import type { DaySummary, SummaryTask } from '../core/models';

const WEEKDAYS_SHORT = ['su', 'ma', 'ti', 'ke', 'to', 'pe', 'la'] as const;
export const NO_DESCRIPTION = '(ei kuvausta)';

/** One row of the summary list. */
export interface SummaryRow {
  /** Identifies the row and the exact values that were copied. */
  key: string;
  /** Booked hours, e.g. `4,0`. */
  hours: string;
  title: string;
  /** Leading ticket codes of the description, e.g. `BLI362126 · T362334`. */
  code: string | null;
  /** The description without the leading codes. */
  name: string;
  hasDescription: boolean;
  /** The running timer belongs to this task. */
  running: boolean;
  /** Actual tracked time, e.g. `3:41`. */
  worked: string;
  /** What a click copies: the Toggl description (empty: nothing to copy). */
  copyText: string;
}

/** What the summary panel renders, derived from the backend summary. */
export interface SummaryView {
  /** E.g. `to 26.11.` */
  dateLabel: string;
  /** Tracked time today, e.g. `7:32`. */
  tracked: string;
  /** Booked total, e.g. `7,5 h`. */
  total: string;
  rows: SummaryRow[];
  running: boolean;
}

/** Minutes as decimal hours with a comma, e.g. 270 → `4,5`. */
export function formatHours(minutes: number): string {
  return (minutes / 60).toFixed(1).replace('.', ',');
}

/**
 * What is pasted into the timesheet: the description only. The hours are
 * typed in by hand (the timesheet does not accept a pasted tab).
 */
export function copyLine(task: SummaryTask): string {
  return task.description;
}

/** A ticket code: starts with a capital letter, contains a digit, e.g. `T362334`. */
const CODE = /^[A-ZÅÄÖ][A-ZÅÄÖ0-9_-]*\d[A-ZÅÄÖ0-9_-]*[:,]?$/;

/**
 * Splits leading ticket codes off a description so that the codes and the
 * text can be shown on their own lines:
 * `BLI362126 T362334 Pakkaus` → `{ code: 'BLI362126 · T362334', name: 'Pakkaus' }`.
 */
export function splitTitle(title: string): { code: string | null; name: string } {
  const words = title.split(/\s+/).filter((w) => w !== '');
  let count = 0;
  while (count < words.length && CODE.test(words[count])) {
    count++;
  }
  const rest = words.slice(count);
  while (rest.length > 0 && /^[-–:·|]+$/.test(rest[0])) {
    rest.shift();
  }
  if (count === 0 || rest.length === 0) {
    return { code: null, name: title };
  }
  const codes = words.slice(0, count).map((w) => w.replace(/[:,]$/, ''));
  return { code: codes.join(' · '), name: rest.join(' ') };
}

export function toSummaryView(summary: DaySummary): SummaryView {
  const rows = summary.tasks.map((task) => ({
    key: `${summary.date}|${task.description}|${task.bookedMinutes}`,
    hours: formatHours(task.bookedMinutes),
    title: task.description || NO_DESCRIPTION,
    ...splitTitle(task.description || NO_DESCRIPTION),
    hasDescription: task.description !== '',
    running: task.running,
    worked: formatDuration(task.workedSecs, false),
    copyText: copyLine(task),
  }));
  const total = `${formatHours(summary.bookedMinutes)} h`;
  return {
    dateLabel: formatDateLabel(summary.date),
    tracked: formatDuration(summary.workedSecs, false),
    total,
    rows,
    running: summary.running,
  };
}

/** `2026-11-26` → `to 26.11.` */
export function formatDateLabel(date: string): string {
  const [year, month, day] = date.split('-').map(Number);
  const weekday = new Date(year, month - 1, day).getDay();
  return `${WEEKDAYS_SHORT[weekday]} ${day}.${month}.`;
}

import { ChangeDetectionStrategy, Component, input } from '@angular/core';

export type IconName =
  | 'pause'
  | 'play'
  | 'flag'
  | 'list'
  | 'chevron-down'
  | 'chevron-up'
  | 'gear'
  | 'copy'
  | 'check'
  | 'warning';

/** Line icons drawn with `currentColor`, sized by the parent's font size. */
@Component({
  selector: 'app-icon',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { 'aria-hidden': 'true' },
  styles: `
    :host {
      display: inline-flex;
      width: 1em;
      height: 1em;
      flex: none;
    }
    svg {
      width: 100%;
      height: 100%;
    }
  `,
  template: `
    <svg
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      stroke-linecap="round"
      stroke-linejoin="round"
    >
      @switch (name()) {
        @case ('pause') {
          <rect x="3.5" y="2.5" width="3" height="11" rx="1" fill="currentColor" stroke="none" />
          <rect x="9.5" y="2.5" width="3" height="11" rx="1" fill="currentColor" stroke="none" />
        }
        @case ('play') {
          <path
            d="M4.5 2.8v10.4a.8.8 0 0 0 1.2.7l8.3-5.2a.8.8 0 0 0 0-1.4L5.7 2.1a.8.8 0 0 0-1.2.7z"
            fill="currentColor"
            stroke="none"
          />
        }
        @case ('flag') {
          <path d="M3.5 14V2.5M3.5 3h8.2l-1.8 3 1.8 3H3.5" stroke-width="1.6" />
        }
        @case ('list') {
          <path d="M5.5 4h8M5.5 8h8M5.5 12h8" stroke-width="1.6" />
          <circle cx="2.5" cy="4" r="1" fill="currentColor" stroke="none" />
          <circle cx="2.5" cy="8" r="1" fill="currentColor" stroke="none" />
          <circle cx="2.5" cy="12" r="1" fill="currentColor" stroke="none" />
        }
        @case ('chevron-down') {
          <path d="M4 6l4 4 4-4" stroke-width="1.8" />
        }
        @case ('chevron-up') {
          <path d="M4 10l4-4 4 4" stroke-width="1.8" />
        }
        @case ('gear') {
          <path
            d="M6.9 1.7h2.2l.35 1.7 1.2.7 1.65-.6 1.1 1.9-1.3 1.15v1.6l1.3 1.15-1.1 1.9-1.65-.6-1.2.7-.35 1.7H6.9l-.35-1.7-1.2-.7-1.65.6-1.1-1.9 1.3-1.15V6.55L2.6 5.4l1.1-1.9 1.65.6 1.2-.7z"
            stroke-width="1.25"
          />
          <circle cx="8" cy="8" r="2" stroke-width="1.25" />
        }
        @case ('copy') {
          <rect x="5" y="5" width="8.5" height="8.5" rx="2" stroke-width="1.4" />
          <path
            d="M10.5 3.2A1.7 1.7 0 0 0 9 2.5H4.2a1.7 1.7 0 0 0-1.7 1.7V9a1.7 1.7 0 0 0 .7 1.4"
            stroke-width="1.4"
          />
        }
        @case ('check') {
          <path d="M3 8.5l3 3 7-7" stroke-width="1.9" />
        }
        @case ('warning') {
          <path d="M8 2l6.5 11.5h-13z" stroke-width="1.4" />
          <path d="M8 6.5v3.2" stroke-width="1.5" />
          <circle cx="8" cy="11.6" r=".8" fill="currentColor" stroke="none" />
        }
      }
    </svg>
  `,
})
export class Icon {
  readonly name = input.required<IconName>();
}

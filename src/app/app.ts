import { ChangeDetectionStrategy, Component, DOCUMENT, effect, inject } from '@angular/core';

import { SettingsService } from './core/settings.service';

import { currentWindowKind } from './core/tauri-env';
import { SettingsWindow } from './settings/settings-window';
import { TimerWindow } from './timer/timer-window';

/** Root component: each Tauri window renders one view, chosen by its label. */
@Component({
  selector: 'app-root',
  imports: [TimerWindow, SettingsWindow],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    @switch (kind) {
      @case ('settings') {
        <app-settings-window />
      }
      @default {
        <app-timer-window />
      }
    }
  `,
})
export class App {
  protected readonly kind = currentWindowKind();

  constructor() {
    // `styles.scss` picks the colors from `data-theme`; without it the
    // macOS appearance decides.
    const root = inject(DOCUMENT).documentElement;
    const settings = inject(SettingsService);
    effect(() => {
      const theme = settings.current()?.theme ?? 'system';
      if (theme === 'system') {
        delete root.dataset['theme'];
      } else {
        root.dataset['theme'] = theme;
      }
    });
  }
}

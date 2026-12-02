import { TestBed } from '@angular/core/testing';

import type { DaySummary } from '../core/models';
import { TauriCommands } from '../core/tauri-commands';
import { DaySummaryPanel } from './day-summary';

describe('DaySummaryPanel', () => {
  const summary: DaySummary = {
    date: '2026-11-26',
    workedSecs: 3 * 3600,
    bookedMinutes: 180,
    running: false,
    tasks: [
      { description: 'T123 Koodaus', workedSecs: 2 * 3600, bookedMinutes: 120, running: true },
      { description: 'Palaveri', workedSecs: 3600, bookedMinutes: 60, running: false },
    ],
  };
  let copyToClipboard: ReturnType<typeof vi.fn>;

  beforeEach(async () => {
    copyToClipboard = vi.fn().mockResolvedValue(undefined);
    await TestBed.configureTestingModule({
      imports: [DaySummaryPanel],
      providers: [
        {
          provide: TauriCommands,
          useValue: { copyToClipboard },
        },
      ],
    }).compileComponents();
  });

  async function render(): Promise<HTMLElement> {
    const fixture = TestBed.createComponent(DaySummaryPanel);
    fixture.componentRef.setInput('summary', structuredClone(summary));
    await fixture.whenStable();
    return fixture.nativeElement as HTMLElement;
  }

  it('lists tasks with booked hours', async () => {
    const element = await render();
    const rows = [...element.querySelectorAll('.task')].map((row) => row.textContent ?? '');
    expect(rows).toHaveLength(2);
    expect(rows[0]).toContain('2,0');
    expect(rows[0]).toContain('Koodaus');
    expect(element.querySelector('.task .code')?.textContent).toBe('T123');
    expect(element.querySelector('.task.running .live')).not.toBeNull();
    expect(element.textContent).toContain('Yhteensä 3,0 h');
  });

  it('copies the description of a row and marks it copied', async () => {
    const element = await render();
    const row = element.querySelectorAll<HTMLButtonElement>('.task')[1];
    row.click();
    await new Promise((resolve) => setTimeout(resolve));
    TestBed.tick();

    expect(copyToClipboard).toHaveBeenCalledWith('Palaveri');
    expect(row.classList).toContain('copied');
    expect(element.querySelector('.foot')?.textContent).toContain('1 / 2 kopioitu');
  });

  it('cannot copy a task without description', async () => {
    summary.tasks[1].description = '';
    const element = await render();
    const row = element.querySelectorAll<HTMLButtonElement>('.task')[1];
    expect(row.disabled).toBe(true);
    expect(row.textContent).toContain('(ei kuvausta)');
    summary.tasks[1].description = 'Palaveri';
  });
});

import { describe, expect, it } from 'vitest';
import { isMac } from '../keys';
import type { Snapshot, SuggestionRow, SuggestResponse } from '../types';
import { createLineup } from './lineup';
import { buildRows, commandTargets } from './rows';

// What the bar offers differs on a Mac. This file runs twice, as Windows and as a Mac (see
// vitest.config.ts), so each side's expectations hold.

function snapshot(extra: Partial<Snapshot> = {}): Snapshot {
  return {
    clipboard: { enabled: true, shortcut: '' },
    notesShortcut: '',
    viewOpens: [],
    launchGroups: [],
    bindings: [],
    power: null,
    timers: [],
    ...extra,
  } as unknown as Snapshot;
}

function response(extra: Partial<SuggestResponse> = {}): SuggestResponse {
  return {
    mode: 'search',
    items: [],
    notice: null,
    preselect: null,
    target: null,
    text: '',
    ...extra,
  };
}

const labels = (rows: SuggestionRow[]) => rows.map((item) => item.label);

describe('the Windows-only Sound view', () => {
  it('is offered on the empty bar once it is the most opened view, except on a Mac', () => {
    const now = Date.now() / 1000;
    const settings = snapshot({ viewOpens: [{ appId: 'sound', uses: 50, lastUsed: now }] });
    const { rows } = buildRows(response({ mode: 'recent' }), {
      snapshot: settings,
      parkedName: '',
      typed: '',
    });
    expect(labels(rows).includes('Sound')).toBe(!isMac);
  });

  it('answers its name as a command, except on a Mac', () => {
    const { rows } = buildRows(response({ text: 'volume' }), {
      snapshot: snapshot(),
      parkedName: '',
      typed: 'volume',
    });
    expect(labels(rows).includes('Sound')).toBe(!isMac);
  });

  it('can take a hotkey, except on a Mac', () => {
    const targets = commandTargets().map((command) => command.target);
    expect(targets).toContain('view:network');
    expect(targets.includes('view:sound')).toBe(!isMac);
  });
});

it("names a file's preview and folder as the platform does", () => {
  const lineup = createLineup({
    snapshot: () => snapshot(),
    now: () => Date.now(),
    query: () => '',
    scope: () => null,
    parkedName: () => '',
    power: () => null,
    agenda: () => null,
    pastAnswers: () => [],
    covered: () => false,
    previewing: () => false,
  });
  const file = { kind: 'file', label: 'notes.txt', query: 'notes.txt', path: '/notes.txt' };
  lineup.show(
    response({ mode: 'recent', items: [{ ...file, target: '', hint: '' } as SuggestionRow] }),
    ''
  );
  lineup.select(0);
  expect(lineup.actions.value.map((action) => action.label)).toEqual(
    isMac
      ? ['Open notes.txt', 'Quick Look', 'Show in Finder', 'Copy path']
      : ['Open notes.txt', 'Preview', 'Show in Explorer', 'Copy path']
  );
});

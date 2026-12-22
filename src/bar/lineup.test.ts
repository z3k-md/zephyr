import { nextTick, shallowReactive } from 'vue';
import { describe, expect, it, vi } from 'vitest';
import type {
  Agenda,
  Binding,
  CalEvent,
  Countdown,
  PortUse,
  PowerPreview,
  Snapshot,
  SuggestionRow,
  SuggestResponse,
} from '../types';
import type { PastAnswer } from './answerHistory';
import { createLineup } from './lineup';

// 08:55 local on a Tuesday; the meeting below starts at 09:00.
const NOW = new Date(2026, 10, 3, 8, 55, 0, 0).getTime();
const MINUTE = 60_000;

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

function row(kind: SuggestionRow['kind'], label: string, extra: Partial<SuggestionRow> = {}) {
  return { kind, label, query: label, target: '', hint: '', ...extra } as SuggestionRow;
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

/** The empty bar's reply: recent rows, nothing chosen. */
function recent(...items: SuggestionRow[]): SuggestResponse {
  return response({ mode: 'recent', items });
}

/** A search for `text` that goes to the web, so its own row leads and takes Enter. */
function web(text: string, ...items: SuggestionRow[]): SuggestResponse {
  return response({ text, target: 'web', items });
}

function preview(extra: Partial<PowerPreview> = {}): PowerPreview {
  return {
    action: 'shutdown',
    label: 'Shut down',
    at: null,
    cancel: false,
    confirm: true,
    exact: true,
    ...extra,
  };
}

function timer(extra: Partial<Countdown> = {}): Countdown {
  return { id: 7, at: NOW / 1000 + 125, seconds: 300, label: 'tea', focus: false, ...extra };
}

function meeting(extra: Partial<CalEvent> = {}): CalEvent {
  const start = NOW + 5 * MINUTE;
  return {
    id: 'e1',
    feedId: 'f',
    color: '#5b8def',
    title: 'Design review',
    startMs: start,
    endMs: start + 45 * MINUTE,
    allDay: false,
    startDate: '',
    endDate: '',
    location: 'Room 4',
    url: 'https://meet.example/abc',
    provider: 'Meet',
    ...extra,
  };
}

function agenda(...events: CalEvent[]): Agenda {
  return { events, feeds: [{ id: 'f' }] } as unknown as Agenda;
}

function port(extra: Partial<PortUse> = {}): PortUse {
  return {
    port: 3000,
    protocol: 'TCP',
    local: '*:3000',
    remote: '',
    state: 'LISTEN',
    pid: 4242,
    name: 'node',
    command: 'node server.js',
    path: '',
    ...extra,
  } as PortUse;
}

const firefox = row('app', 'Firefox', { appId: 'firefox', section: 'recent' });
const chrome = row('app', 'Chrome', { appId: 'chrome', section: 'recent' });

interface State {
  snapshot: Snapshot | null;
  now: number;
  query: string;
  scope: { bang: string } | null;
  parkedName: string;
  power: PowerPreview | null;
  agenda: Agenda | null;
  pastAnswers: PastAnswer[];
  covered: boolean;
  previewing: boolean;
}

function setup(over: Partial<State> = {}) {
  const state = shallowReactive<State>({
    snapshot: snapshot(),
    now: NOW,
    query: '',
    scope: null,
    parkedName: '',
    power: null,
    agenda: null,
    pastAnswers: [],
    covered: false,
    previewing: false,
    ...over,
  });
  const lapsed = vi.fn();
  const lineup = createLineup(
    {
      snapshot: () => state.snapshot,
      now: () => state.now,
      query: () => state.query,
      scope: () => state.scope,
      parkedName: () => state.parkedName,
      power: () => state.power,
      agenda: () => state.agenda,
      pastAnswers: () => state.pastAnswers,
      covered: () => state.covered,
      previewing: () => state.previewing,
    },
    lapsed
  );
  /** Types `text`, then shows the reply for it. */
  async function type(text: string, reply: SuggestResponse) {
    state.query = text;
    await nextTick();
    lineup.show(reply, text);
  }
  const labels = () => lineup.rows.value.map((item) => item.label);
  const kinds = () => lineup.rows.value.map((item) => item.kind);
  const menu = () => lineup.actions.value.map((item) => item.label);
  return { state, lineup, lapsed, type, labels, kinds, menu };
}

/** A lineup whose first row is `item`, selected. */
function selecting(item: SuggestionRow, over: Partial<State> = {}) {
  const made = setup(over);
  made.lineup.show(recent(item), '');
  made.lineup.select(0);
  return made;
}

describe('rows', () => {
  it('has none before the first reply', () => {
    const { lineup } = setup();
    expect(lineup.rows.value).toEqual([]);
    expect(lineup.selected.value).toBe(-1);
  });

  it('lists the recent rows and then the views on the empty bar, with none selected', () => {
    const { lineup, labels } = setup();
    lineup.show(recent(firefox), '');
    expect(labels()).toEqual(['Firefox', 'Clipboard history', 'Notes', 'Network', 'IP address']);
    expect(lineup.selected.value).toBe(-1);
  });

  it('offers a parked workspace first among the views', () => {
    const { lineup, labels } = setup({ parkedName: 'Shell' });
    lineup.show(recent(firefox), '');
    expect(labels().slice(0, 2)).toEqual(['Firefox', 'Back to Shell']);
  });

  it('puts the web row on top and selects it', async () => {
    const { lineup, type, labels } = setup();
    await type('hello', web('hello', row('remote', 'hello world')));
    expect(labels()).toEqual(['hello', 'hello world']);
    expect(lineup.selectedRow.value).toMatchObject({ kind: 'query', target: 'web' });
  });

  it.each([
    ['web', 'glyph:google', 'Search · AI Mode'],
    ['url', 'glyph:link', 'Open'],
  ])('gives the %s row its icon and hint', async (target, icon, hint) => {
    const { lineup, type } = setup();
    await type('hello', response({ text: 'hello', target, items: [row('remote', 'hello world')] }));
    expect(lineup.rows.value[0]).toMatchObject({
      kind: 'query',
      label: 'hello',
      target,
      icon,
      hint,
    });
    expect(lineup.rows.value[1].label).toBe('hello world');
  });

  it('keeps the row Rust chose when it sends one', async () => {
    const { lineup, type, kinds } = setup();
    const page = row('setting', 'Wi-Fi settings', { settingId: 'wifi' });
    await type('wifi', response({ text: 'wifi', target: 'web', preselect: 0, items: [page] }));
    expect(kinds()).toEqual(['setting', 'query']);
    expect(lineup.selected.value).toBe(0);
  });

  it.each([
    ['typing', 'Typing test'],
    ['clipboard', 'Clipboard history'],
    ['color picker', 'Pick a color from the screen'],
  ])('gives Enter to a command named outright: %s', async (text, label) => {
    const { lineup, type } = setup();
    await type(text, web(text));
    expect(lineup.selectedRow.value).toMatchObject({ kind: 'view', label });
    expect(lineup.selected.value).toBe(0);
  });

  it('lists a command under the web row while its name is only begun', async () => {
    const { lineup, type, labels } = setup();
    await type('typ', web('typ'));
    expect(labels()).toEqual(['typ', 'Typing test']);
    expect(lineup.selected.value).toBe(0);
  });

  it.each(['pick color', 'eyedropper'])('knows the color picker as %s', async (text) => {
    const { type, labels } = setup();
    await type(text, web(text));
    expect(labels()).toContain('Pick a color from the screen');
  });

  it('shows the shortcuts Settings gives Clipboard history and Notes', async () => {
    const keyed = snapshot({
      clipboard: { enabled: true, shortcut: 'Alt+V' } as Snapshot['clipboard'],
      notesShortcut: 'Alt+N',
    });
    const { lineup, type } = setup({ snapshot: keyed });
    const keysOf = (label: string) => lineup.rows.value.find((item) => item.label === label)?.keys;
    lineup.show(recent(), '');
    expect(keysOf('Clipboard history')).toHaveLength(2);
    expect(keysOf('Notes')).toHaveLength(2);
    expect(keysOf('Network')).toBeUndefined();
    await type('note', web('note'));
    expect(keysOf('Notes')).toHaveLength(2);
  });

  it('leaves the clipboard out while it is off', async () => {
    const off = snapshot({ clipboard: { enabled: false } as Snapshot['clipboard'] });
    const { type, labels } = setup({ snapshot: off });
    await type('clipboard', web('clipboard'));
    expect(labels()).not.toContain('Clipboard history');
  });

  it('lets an app with that exact name keep Enter over a command', async () => {
    const { lineup, type } = setup();
    const terminal = row('app', 'Terminal', { appId: 'terminal' });
    await type('terminal', response({ text: 'terminal', items: [terminal], preselect: 0 }));
    expect(lineup.selectedRow.value).toMatchObject({ kind: 'app', label: 'Terminal' });
  });

  it('selects the network card for "ping"', async () => {
    const { lineup, type, kinds } = setup();
    await type('ping', web('ping'));
    expect(kinds().slice(0, 2)).toEqual(['netCard', 'view']);
    expect(lineup.rows.value[1]).toMatchObject({ target: 'speedtest' });
    expect(lineup.selected.value).toBe(0);
  });

  it('puts an alias typed exactly above everything, selected', async () => {
    const binding: Binding = {
      target: 'app:code',
      label: 'VS Code',
      hotkey: '',
      alias: 'vs',
      direct: false,
    };
    const { lineup, type } = setup({ snapshot: snapshot({ bindings: [binding] }) });
    await type('vs', web('vs'));
    expect(lineup.selected.value).toBe(0);
    expect(lineup.selectedRow.value).toMatchObject({ kind: 'app', appId: 'code' });
  });

  it('adds a "Run in shell" row under a line that reads like a command', async () => {
    const { lineup, type, labels } = setup();
    await type('git status', web('git status'));
    expect(labels()).toEqual(['git status', 'Run in shell']);
    expect(lineup.selected.value).toBe(0);
  });

  it('shows nothing while something covers the rows, and keeps the selection for after', async () => {
    const { state, lineup, type, labels } = setup();
    await type('hello', web('hello', row('remote', 'hello world')));
    state.covered = true;
    expect(lineup.rows.value).toEqual([]);
    expect(lineup.selectedRow.value).toBeUndefined();
    expect(lineup.shown.value).toBe(0);
    state.covered = false;
    expect(labels()).toEqual(['hello', 'hello world']);
    expect(lineup.selected.value).toBe(0);
  });
});

describe('power rows', () => {
  it('lead, and a command named outright takes Enter', async () => {
    const { lineup, type, labels } = setup({ power: preview() });
    await type('shutdown', web('shutdown'));
    expect(labels()).toEqual([
      'Shut down',
      'Shut down in 5 minutes',
      'Shut down in 15 minutes',
      'Shut down in 1 hour',
      'shutdown',
    ]);
    expect(lineup.selected.value).toBe(0);
  });

  it('lead without taking Enter while the command is only begun', async () => {
    const { lineup, type } = setup({ power: preview({ exact: false }) });
    await type('shut', web('shut'));
    expect(lineup.selected.value).toBe(4);
    expect(lineup.selectedRow.value).toMatchObject({ kind: 'query', label: 'shut' });
  });

  it('show a schedule first, counting down, with the named command still taking Enter', async () => {
    const pending = { action: 'restart', at: NOW / 1000 + 30 * 60 } as Snapshot['power'];
    const { lineup, type, labels } = setup({
      snapshot: snapshot({ power: pending }),
      power: preview({ label: 'Cancel restart', action: 'restart', cancel: true }),
    });
    await type('cancel restart', web('cancel restart'));
    expect(labels().slice(0, 2)).toEqual(['Restarting in 30m', 'Cancel restart']);
    expect(lineup.selected.value).toBe(1);
  });

  it('leave a cancel out when nothing is scheduled', async () => {
    const { type, kinds } = setup({ power: preview({ cancel: true }) });
    await type('cancel shutdown', web('cancel shutdown'));
    expect(kinds()).toEqual(['query']);
  });

  it('time the delays under a plain command from the clock', async () => {
    const { lineup, type } = setup({ power: preview() });
    await type('shutdown', web('shutdown'));
    expect(lineup.rows.value[1].power).toMatchObject({
      at: Math.floor(NOW / 1000) + 300,
      confirm: false,
      exact: false,
    });
  });
});

describe('timer and focus rows', () => {
  it('lead with the start row, which takes Enter ahead of running timers', async () => {
    const { lineup, type, labels } = setup({ snapshot: snapshot({ timers: [timer()] }) });
    await type('timer 5m', web('timer 5m'));
    expect(labels()).toEqual(['Start a 5 minutes timer', 'tea · 2:05', 'timer 5m']);
    expect(lineup.selected.value).toBe(0);
  });

  it('show running timers on the empty bar without taking Enter', () => {
    const { lineup, labels } = setup({ snapshot: snapshot({ timers: [timer()] }) });
    lineup.show(recent(firefox), '');
    expect(labels().slice(0, 2)).toEqual(['tea · 2:05', 'Firefox']);
    expect(lineup.selected.value).toBe(-1);
  });

  it('offer presets under a bare "focus" without taking Enter from the search', async () => {
    const { lineup, type, labels } = setup();
    await type('focus', web('focus'));
    expect(labels()).toEqual([
      'Start a 25 minutes focus',
      'Start a 50 minutes focus',
      'Start a 1h 30m focus',
      'focus',
    ]);
    expect(lineup.selected.value).toBe(3);
  });

  it('give Enter to a focus session with a length or a name', async () => {
    const { lineup, type } = setup();
    await type('focus 50m', web('focus 50m'));
    expect(lineup.selectedRow.value).toMatchObject({
      kind: 'timer',
      label: 'Start a 50 minutes focus',
    });
    expect(lineup.selected.value).toBe(0);
  });

  it('sit above power rows', () => {
    const pending = { action: 'shutdown', at: NOW / 1000 + 600 } as Snapshot['power'];
    const { lineup, kinds } = setup({ snapshot: snapshot({ timers: [timer()], power: pending }) });
    lineup.show(recent(firefox), '');
    expect(kinds().slice(0, 3)).toEqual(['timerPending', 'powerPending', 'app']);
  });
});

describe('calendar rows', () => {
  it('lead the empty bar with a meeting about to start, which takes Enter when it has a link', () => {
    const { lineup, labels } = setup({ agenda: agenda(meeting()) });
    lineup.show(recent(firefox), '');
    expect(labels().slice(0, 2)).toEqual(['Design review · in 5 min', 'Firefox']);
    expect(lineup.selected.value).toBe(0);
  });

  it('lead with a meeting that has no link without selecting it', () => {
    const { lineup, kinds } = setup({ agenda: agenda(meeting({ url: '' })) });
    lineup.show(recent(firefox), '');
    expect(kinds().slice(0, 2)).toEqual(['calendarSoon', 'app']);
    expect(lineup.selected.value).toBe(-1);
  });

  it('put the meeting above timers and power', () => {
    const pending = { action: 'shutdown', at: NOW / 1000 + 600 } as Snapshot['power'];
    const { lineup, kinds } = setup({
      agenda: agenda(meeting()),
      snapshot: snapshot({ timers: [timer()], power: pending }),
    });
    lineup.show(recent(firefox), '');
    expect(kinds().slice(0, 4)).toEqual(['calendarSoon', 'timerPending', 'powerPending', 'app']);
    expect(lineup.selected.value).toBe(0);
  });

  it('keep the meeting off a search and off a scoped search', async () => {
    const { state, lineup, type, kinds } = setup({ agenda: agenda(meeting()) });
    await type('hello', web('hello'));
    expect(kinds()).toEqual(['query']);
    state.scope = { bang: 'f' };
    await type('', response({ items: [row('file', 'notes.txt', { path: '/notes.txt' })] }));
    expect(kinds()).toEqual(['file']);
    expect(lineup.selected.value).toBe(-1);
  });

  it('show only the day for "agenda", with the next meeting selected', async () => {
    const earlier = meeting({ id: 'e0', title: 'Standup', startMs: NOW - 60 * MINUTE, endMs: NOW });
    const { lineup, type, labels } = setup({ agenda: agenda(meeting(), earlier) });
    await type('agenda', web('agenda', row('remote', 'agenda template')));
    expect(labels()).toEqual(['Standup', 'Design review']);
    expect(lineup.selected.value).toBe(1);
  });

  it('list the day under the other results for a bare "cal"', async () => {
    const calculator = row('app', 'Calculator', { appId: 'calc' });
    const { lineup, type, labels } = setup({ agenda: agenda(meeting()) });
    await type('cal', response({ text: 'cal', items: [calculator], preselect: 0 }));
    expect(labels()).toEqual(['Calculator', 'Design review']);
    expect(lineup.selected.value).toBe(0);
  });

  it('leave "cal" an ordinary search until a calendar is added', async () => {
    const { type, kinds } = setup({ agenda: { events: [], feeds: [] } });
    await type('agenda', web('agenda'));
    expect(kinds()).toEqual(['query']);
  });
});

describe('a scoped search', () => {
  it('does not read its text as a command, a timer or a day', async () => {
    const file = row('file', 'timer 5m.txt', { path: '/timer 5m.txt' });
    const { state, lineup, type, labels } = setup({ agenda: agenda(meeting()) });
    state.scope = { bang: 'f' };
    await type('timer 5m', response({ text: 'timer 5m', items: [file], preselect: 0 }));
    expect(labels()).toEqual(['timer 5m.txt']);
    expect(lineup.selected.value).toBe(0);
    await type('agenda', response({ text: 'agenda', items: [file], preselect: 0 }));
    expect(labels()).toEqual(['timer 5m.txt']);
    await type('typing', response({ text: 'typing', items: [file], preselect: 0 }));
    expect(labels()).toEqual(['timer 5m.txt']);
  });

  // Running timers, a power schedule and the shell row are not held back by a scope.
  it('still leads with running timers and a power schedule, and offers the shell', async () => {
    const pending = { action: 'shutdown', at: NOW / 1000 + 600 } as Snapshot['power'];
    const file = row('file', 'status.md', { path: '/status.md' });
    const { state, lineup, type, kinds } = setup({
      snapshot: snapshot({ timers: [timer()], power: pending }),
    });
    state.scope = { bang: 'f' };
    await type('git status', response({ text: 'git status', items: [file], preselect: 0 }));
    expect(kinds()).toEqual(['timerPending', 'powerPending', 'file', 'view']);
    expect(lineup.selectedRow.value).toMatchObject({ kind: 'file' });
  });
});

describe('selection', () => {
  it('stays on its row while a countdown ticks', () => {
    const { state, lineup, labels } = setup({ snapshot: snapshot({ timers: [timer()] }) });
    lineup.show(recent(firefox), '');
    lineup.move(1);
    expect(lineup.selected.value).toBe(0);
    state.now = NOW + 1000;
    expect(labels()[0]).toBe('tea · 2:04');
    expect(lineup.selected.value).toBe(0);
  });

  it('stays where it is when the same rows only change which one is next', async () => {
    const standup = meeting({
      id: 'e0',
      title: 'Standup',
      startMs: NOW - 10 * MINUTE,
      endMs: NOW + 5 * MINUTE,
    });
    const review = meeting({ startMs: NOW + 30 * MINUTE, endMs: NOW + 75 * MINUTE });
    const { state, lineup, type } = setup({ agenda: agenda(standup, review) });
    await type('agenda', web('agenda'));
    expect(lineup.selectedRow.value?.label).toBe('Standup');
    // Standup ends, so the review is next, but the highlight is not moved for the user.
    state.now = NOW + 6 * MINUTE;
    expect(lineup.rows.value[0].calendar?.past).toBe(true);
    expect(lineup.selectedRow.value?.label).toBe('Standup');
  });

  it('leaves the rows alone on a tick that none of them shows', async () => {
    const { state, lineup, type } = setup({
      snapshot: snapshot({ timers: [timer()] }),
      agenda: agenda(meeting()),
    });
    await type('hello', web('hello', row('remote', 'hello world')));
    const before = lineup.rows.value;
    state.now = NOW + 1000;
    expect(lineup.rows.value).toBe(before);
  });

  it('follows the row the user moved to when rows arrive above it', () => {
    const { state, lineup } = setup({ agenda: agenda(meeting({ startMs: NOW + 20 * MINUTE })) });
    lineup.show(recent(firefox, chrome), '');
    lineup.move(1);
    lineup.move(1);
    expect(lineup.selectedRow.value?.label).toBe('Chrome');
    // The meeting comes within ten minutes and takes the top row.
    state.now = NOW + 11 * MINUTE;
    expect(lineup.rows.value[0].kind).toBe('calendarSoon');
    expect(lineup.selected.value).toBe(2);
    expect(lineup.selectedRow.value?.label).toBe('Chrome');
  });

  it('selects nothing once the row the user moved to has left', () => {
    const { state, lineup } = setup({ snapshot: snapshot({ timers: [timer()] }) });
    lineup.show(recent(firefox), '');
    lineup.move(1);
    expect(lineup.selectedRow.value?.kind).toBe('timerPending');
    state.snapshot = snapshot();
    expect(lineup.selected.value).toBe(-1);
  });

  it('takes the new preselect as rows change while the user has not moved', () => {
    const { state, lineup } = setup({ agenda: agenda(meeting({ startMs: NOW + 20 * MINUTE })) });
    lineup.show(recent(firefox), '');
    expect(lineup.selected.value).toBe(-1);
    state.now = NOW + 11 * MINUTE;
    expect(lineup.selectedRow.value?.kind).toBe('calendarSoon');
    // Five minutes after it started, the meeting row leaves and takes the selection with it.
    state.now = NOW + 26 * MINUTE;
    expect(lineup.rows.value[0].kind).toBe('app');
    expect(lineup.selected.value).toBe(-1);
  });

  it('keeps the highlight where it is until the new text has results, then lets them choose', async () => {
    const { state, lineup, type } = setup();
    await type('hel', web('hel', row('remote', 'hello'), row('remote', 'help')));
    lineup.move(1);
    lineup.move(1);
    expect(lineup.selected.value).toBe(2);
    state.query = 'hell';
    await nextTick();
    expect(lineup.selected.value).toBe(2);
    lineup.show(web('hell', row('remote', 'hello'), row('remote', 'hell')), 'hell');
    expect(lineup.selected.value).toBe(0);
  });

  it('follows the moved-to row when later results for the same text arrive', async () => {
    const { lineup, type } = setup();
    await type('hel', web('hel', row('remote', 'hello')));
    lineup.move(1);
    lineup.show(web('hel', firefox, row('remote', 'hello')), 'hel');
    expect(lineup.selectedRow.value?.label).toBe('hello');
    expect(lineup.selected.value).toBe(2);
  });

  it('moves from the preselected row for an arrow pressed before the rows arrived', () => {
    const { lineup } = setup();
    lineup.move(1);
    expect(lineup.selected.value).toBe(-1);
    lineup.show(web('hel', row('remote', 'hello'), row('remote', 'help')), 'hel');
    expect(lineup.selected.value).toBe(1);
  });

  it('lands an early arrow on the first or last row when nothing is preselected', () => {
    const down = setup();
    down.lineup.move(1);
    down.lineup.move(1);
    down.lineup.show(recent(firefox, chrome), '');
    // Two presses, but with no row to start from the first row is as far as they go.
    expect(down.lineup.selected.value).toBe(0);
    const up = setup();
    up.lineup.move(-1);
    up.lineup.show(recent(firefox, chrome), '');
    expect(up.lineup.selectedRow.value?.label).toBe('IP address');
  });

  it('holds an early arrow through a reply with no rows, and drops it once the rows are covered', async () => {
    const held = setup();
    held.state.scope = { bang: 'f' };
    await nextTick();
    held.lineup.move(1);
    held.lineup.show(response({ text: 'zzz' }), 'zzz');
    expect(held.lineup.rows.value).toEqual([]);
    held.lineup.show(response({ text: 'zz', items: [row('file', 'zz.txt')] }), 'zz');
    expect(held.lineup.selected.value).toBe(0);

    const dropped = setup();
    dropped.lineup.move(1);
    dropped.state.covered = true;
    await nextTick();
    dropped.state.covered = false;
    dropped.lineup.show(recent(firefox), '');
    expect(dropped.lineup.selected.value).toBe(-1);
  });

  it('wraps the arrows among the rows that fit', () => {
    const { lineup } = setup();
    lineup.show(recent(firefox, chrome), '');
    expect(lineup.shown.value).toBe(6);
    lineup.fit(3);
    expect(lineup.shown.value).toBe(3);
    lineup.move(-1);
    expect(lineup.selected.value).toBe(2);
    lineup.move(1);
    expect(lineup.selected.value).toBe(0);
    lineup.move(-1);
    expect(lineup.selected.value).toBe(2);
  });

  it('brings a selection below the fold back among the rows that fit', async () => {
    const { lineup, type } = setup();
    const page = row('setting', 'Wi-Fi', { settingId: 'wifi' });
    const items = [firefox, chrome, row('remote', 'a'), row('remote', 'b'), page];
    await type('w', response({ text: 'w', items, preselect: 4 }));
    lineup.fit(3);
    expect(lineup.selected.value).toBe(4);
    lineup.move(-1);
    expect(lineup.selected.value).toBe(1);
  });

  it('counts the pointer as a move, unless it is on the row already selected', async () => {
    const pointed = setup();
    await pointed.type('hel', web('hel', row('remote', 'hello')));
    pointed.lineup.hover(1);
    pointed.lineup.show(web('hel', firefox, row('remote', 'hello')), 'hel');
    expect(pointed.lineup.selectedRow.value?.label).toBe('hello');

    const still = setup();
    await still.type('hel', web('hel', row('remote', 'hello')));
    still.lineup.hover(0);
    still.lineup.show(response({ text: 'hel', items: [firefox], preselect: 0 }), 'hel');
    expect(still.lineup.selectedRow.value?.label).toBe('Firefox');
  });

  it('does not count a row picked for the user as their move', async () => {
    const { lineup, type } = setup();
    await type('hel', web('hel', row('remote', 'hello')));
    lineup.select(1);
    expect(lineup.selectedRow.value?.label).toBe('hello');
    lineup.show(web('hel', firefox, row('remote', 'hello')), 'hel');
    expect(lineup.selected.value).toBe(0);
  });

  it('clears when the scope changes, and lets the scoped results choose', async () => {
    const { state, lineup, type } = setup();
    await type('rep', web('rep', row('remote', 'report')));
    lineup.move(1);
    state.scope = { bang: 'f' };
    await nextTick();
    expect(lineup.selected.value).toBe(-1);
    const file = row('file', 'report.pdf', { path: '/report.pdf' });
    lineup.show(response({ text: 'rep', items: [file], preselect: 0 }), 'rep');
    expect(lineup.selected.value).toBe(0);
  });
});

describe('a second Enter', () => {
  it('is asked for before shutting down, and the row says so', async () => {
    const { lineup, type } = setup({ power: preview() });
    await type('shutdown', web('shutdown'));
    const first = lineup.on('enter');
    expect(first).toEqual({
      do: 'arm',
      arm: { kind: 'power', key: 'shutdown:now' },
      notice: 'Press Enter again to shut down, or Esc to back out',
    });
    expect(lineup.rows.value[0].hint).toBe('Run');
    lineup.arm({ kind: 'power', key: 'shutdown:now' });
    expect(lineup.rows.value[0]).toMatchObject({
      hint: 'Enter again to confirm',
      keyHints: [{ keys: 'enter', label: 'again to confirm' }],
    });
    expect(lineup.selected.value).toBe(0);
    expect(lineup.on('enter')).toEqual({ do: 'power', preview: preview() });
  });

  it('is skipped for sleep, for a schedule, and for the delays under a command', async () => {
    const sleep = setup({ power: preview({ action: 'sleep', label: 'Sleep', confirm: false }) });
    await sleep.type('sleep', web('sleep'));
    expect(sleep.lineup.on('enter')).toMatchObject({ do: 'power' });

    const later = preview({ label: 'Shut down in 30 minutes', at: NOW / 1000 + 1800 });
    const scheduled = setup({ power: later });
    await scheduled.type('shutdown in 30m', web('shutdown in 30m'));
    expect(scheduled.lineup.on('enter')).toEqual({ do: 'power', preview: later });

    const delays = setup({ power: preview() });
    await delays.type('shutdown', web('shutdown'));
    delays.lineup.select(1);
    expect(delays.lineup.on('enter')).toMatchObject({
      do: 'power',
      preview: { label: 'Shut down in 5 minutes', confirm: false },
    });
  });

  it('stops waiting when the text changes or Esc backs out', async () => {
    const { state, lineup, type } = setup({ power: preview() });
    await type('shutdown', web('shutdown'));
    lineup.arm({ kind: 'power', key: 'shutdown:now' });
    state.query = 'shutdow';
    await nextTick();
    expect(lineup.on('enter')).toMatchObject({ do: 'arm' });

    lineup.arm({ kind: 'power', key: 'shutdown:now' });
    expect(lineup.disarm()).toBe(true);
    expect(lineup.disarm()).toBe(false);
    expect(lineup.rows.value[0].hint).toBe('Run');
  });

  // Only a port's quit is tied to its row; a power command keeps waiting through the arrows.
  it('still waits on a power command after the selection moves away and back', async () => {
    const { lineup, lapsed, type } = setup({ power: preview() });
    await type('shutdown', web('shutdown'));
    lineup.arm({ kind: 'power', key: 'shutdown:now' });
    lineup.move(1);
    await nextTick();
    lineup.move(-1);
    await nextTick();
    expect(lineup.on('enter')).toEqual({ do: 'power', preview: preview() });
    expect(lapsed).not.toHaveBeenCalled();
  });

  it('quits a port’s process only after the menu asked for it', () => {
    const { lineup } = selecting(row('port', 'node', { portUse: port() }));
    expect(lineup.on('enter')).toEqual({ do: 'showProcess', pid: 4242 });
    expect(lineup.confirmText.value).toBe('');
    const quit = lineup.actions.value.find((item) => item.label === 'Quit node');
    expect(quit?.action).toEqual({
      do: 'arm',
      arm: { kind: 'port', pid: 4242, force: false },
      notice: 'Press Enter to quit node, or Esc to back out',
    });
    lineup.arm({ kind: 'port', pid: 4242, force: false });
    expect(lineup.on('enter')).toEqual({
      do: 'quitProcess',
      pid: 4242,
      name: 'node',
      force: false,
    });
    expect(lineup.confirmText.value).toBe('Quit node?');
  });

  it('force quits when that was asked, and lets the card do the asking', () => {
    const { lineup } = selecting(row('portCard', ':3000', { portUse: port({ name: '' }) }));
    const force = lineup.actions.value.find((item) => item.label === 'Force quit PID 4242');
    expect(force?.action).toEqual({
      do: 'arm',
      arm: { kind: 'port', pid: 4242, force: true },
      notice: null,
    });
    lineup.arm({ kind: 'port', pid: 4242, force: true });
    expect(lineup.on('enter')).toEqual({
      do: 'quitProcess',
      pid: 4242,
      name: 'PID 4242',
      force: true,
    });
    expect(lineup.confirmText.value).toBe('Force quit PID 4242?');
  });

  it('drops a port’s quit when the selection leaves its row', async () => {
    const { lineup, lapsed } = selecting(row('port', 'node', { portUse: port() }));
    lineup.arm({ kind: 'port', pid: 4242, force: false });
    lineup.move(1);
    await nextTick();
    expect(lapsed).toHaveBeenCalledTimes(1);
    lineup.move(-1);
    await nextTick();
    expect(lineup.on('enter')).toEqual({ do: 'showProcess', pid: 4242 });
    expect(lapsed).toHaveBeenCalledTimes(1);
  });

  // The quit is dropped a moment after the selection moves, and it is matched by process.
  // A number key selects and runs in one go, so on another port of the same process it
  // still confirms the quit.
  it('confirms a waiting quit on another row of the same process picked in the same moment', () => {
    const made = setup();
    const first = row('port', 'node :3000', { portUse: port() });
    const second = row('port', 'node :3001', { portUse: port({ port: 3001 }) });
    made.lineup.show(recent(first, second), '');
    made.lineup.select(0);
    made.lineup.arm({ kind: 'port', pid: 4242, force: false });
    made.lineup.select(1);
    expect(made.lineup.selectedRow.value?.label).toBe('node :3001');
    expect(made.lineup.on('enter')).toMatchObject({ do: 'quitProcess', pid: 4242 });
  });

  it('waits on one thing at a time', async () => {
    const { lineup, type } = setup({ power: preview() });
    await type('shutdown', web('shutdown'));
    lineup.arm({ kind: 'power', key: 'shutdown:now' });
    lineup.arm({ kind: 'port', pid: 1, force: false });
    expect(lineup.on('enter')).toMatchObject({ do: 'arm' });
  });
});

describe('Enter', () => {
  it('runs the typed text when no row is selected, behind its scope’s bang', async () => {
    const { state, lineup } = setup();
    state.query = 'budget';
    expect(lineup.on('enter')).toEqual({ do: 'run', text: 'budget', interpret: true });
    state.scope = { bang: 'f' };
    expect(lineup.on('enter')).toEqual({ do: 'run', text: '!f budget', interpret: true });
  });

  it.each<[string, SuggestionRow, unknown]>([
    [
      'copies a calculation and keeps it',
      row('answer', '84', { subtitle: '12 * 7', icon: 'glyph:calculator' }),
      { do: 'copy', text: '84', remember: { question: '12 * 7', answer: '84' } },
    ],
    [
      'copies a time without keeping it',
      row('answer', '9:41 PM', { subtitle: 'time in tokyo', icon: 'glyph:clock' }),
      { do: 'copy', text: '9:41 PM' },
    ],
    [
      'copies the address on the IP card',
      row('netCard', '192.168.1.5', { target: 'ip' }),
      { do: 'copy', text: '192.168.1.5' },
    ],
    [
      'opens Network from the network card',
      row('netCard', 'Network', { target: 'network' }),
      { do: 'view', id: 'network' },
    ],
    [
      'starts a timer',
      row('timer', 'Start', { timer: { seconds: 300, label: 'tea' } }),
      { do: 'startTimer', seconds: 300, label: 'tea', focus: false },
    ],
    [
      'starts a focus session',
      row('timer', 'Start', { timer: { seconds: 1500, label: '', focus: true } }),
      { do: 'startTimer', seconds: 1500, label: '', focus: true },
    ],
    [
      'cancels a running timer',
      row('timerPending', 'tea', { timer: { id: 7, seconds: 300, label: 'tea', focus: false } }),
      { do: 'cancelTimer', id: 7, focus: false },
    ],
    [
      'ends a focus session',
      row('timerPending', 'deep', { timer: { id: 8, seconds: 1500, label: '', focus: true } }),
      { do: 'cancelTimer', id: 8, focus: true },
    ],
    ['cancels a power schedule', row('powerPending', 'Restarting'), { do: 'cancelPower' }],
    [
      'cancels a power schedule from a cancel command',
      row('power', 'Cancel restart', { power: preview({ cancel: true }) }),
      { do: 'cancelPower' },
    ],
    [
      'opens a bookmark',
      row('bookmark', 'News', { query: 'https://news.example' }),
      { do: 'open', url: 'https://news.example', clears: 'textAndNotice' },
    ],
    ['opens a note', row('note', 'Ideas', { noteId: 'n1' }), { do: 'note', id: 'n1' }],
    [
      'starts a note with the text',
      row('noteNew', 'New note', { query: 'buy milk' }),
      { do: 'newNote', text: 'buy milk' },
    ],
    ['opens a view', row('view', 'Shell', { target: 'shell' }), { do: 'view', id: 'shell' }],
    ['opens an app', firefox, { do: 'launch', appId: 'firefox', window: 'front' }],
    [
      'switches to a window',
      row('window', 'Inbox', { window: 11, appId: 'mail' }),
      { do: 'switch', handle: 11 },
    ],
    [
      'opens a settings page',
      row('setting', 'Wi-Fi', { settingId: 'wifi' }),
      { do: 'setting', id: 'wifi' },
    ],
    [
      'opens a file',
      row('file', 'notes.txt', { path: '/notes.txt' }),
      { do: 'file', path: '/notes.txt' },
    ],
    [
      'searches a past search as it is',
      row('history', 'cats', { target: 'web' }),
      { do: 'run', text: 'cats', interpret: false },
    ],
    [
      'searches a suggestion as it is',
      row('remote', 'cat videos', { target: 'web' }),
      { do: 'run', text: 'cat videos', interpret: false },
    ],
  ])('%s', (_, item, action) => {
    expect(selecting(item).lineup.on('enter')).toEqual(action);
  });

  it('joins a meeting, copies one with no link, and opens Settings to add a calendar', async () => {
    const joined = setup({ agenda: agenda(meeting()) });
    await joined.type('agenda', web('agenda'));
    expect(joined.lineup.on('enter')).toEqual({
      do: 'open',
      url: 'https://meet.example/abc',
      clears: 'text',
    });

    const offline = setup({ agenda: agenda(meeting({ url: '' })) });
    await offline.type('agenda', web('agenda'));
    expect(offline.lineup.on('enter')).toMatchObject({ do: 'copy' });
    expect(offline.lineup.on('enter')).toMatchObject({
      text: expect.stringContaining('Design review'),
    });

    const setupRow = row('calendar', 'Add a calendar in Settings', {
      calendar: { id: 'setup', color: '', time: '', url: '', details: '', past: false },
    });
    expect(selecting(setupRow).lineup.on('enter')).toEqual({ do: 'settings' });
  });

  it('does nothing on an empty day or on a meeting about to start that has no link', async () => {
    const empty = setup({ agenda: agenda() });
    await empty.type('agenda', web('agenda'));
    expect(empty.labels()).toEqual(['Nothing today']);
    expect(empty.lineup.selected.value).toBe(0);
    expect(empty.lineup.on('enter')).toBeNull();

    const soon = setup({ agenda: agenda(meeting({ url: '' })) });
    soon.lineup.show(recent(firefox), '');
    soon.lineup.select(0);
    expect(soon.lineup.on('enter')).toBeNull();
  });

  it('sends the text now in the box from the web row, as Enter with no row would', async () => {
    const { state, lineup, type } = setup();
    await type('hel', web('hel'));
    state.query = 'hello';
    expect(lineup.on('enter')).toEqual({ do: 'run', text: 'hello', interpret: true });
  });

  it('searches plainly from a web row that sits under a settings page', async () => {
    const { lineup, type } = setup();
    const page = row('setting', 'Wi-Fi settings', { settingId: 'wifi' });
    await type('wifi', response({ text: 'wifi', target: 'web', preselect: 0, items: [page] }));
    lineup.select(1);
    expect(lineup.on('enter')).toEqual({ do: 'run', text: 'wifi', interpret: false });
  });

  it('falls back to searching the row’s text when a row lacks what its kind opens', () => {
    const app = row('app', 'Ghost');
    expect(selecting(app).lineup.on('enter')).toEqual({
      do: 'run',
      text: 'Ghost',
      interpret: false,
    });
  });

  it('acts on nothing a covered list holds', async () => {
    const { state, lineup, type } = setup();
    await type('fire', response({ text: 'fire', items: [firefox], preselect: 0 }));
    state.covered = true;
    expect(lineup.on('enter')).toEqual({ do: 'run', text: 'fire', interpret: true });
  });
});

describe('the other row keys', () => {
  const file = row('file', 'notes.txt', { path: '/notes.txt' });

  it('show a file in its folder, copy its path and preview it', () => {
    const { lineup } = selecting(file);
    expect(lineup.on('mod+enter')).toEqual({ do: 'reveal', path: '/notes.txt' });
    expect(lineup.on('mod+shift+c')).toEqual({ do: 'copyPath', path: '/notes.txt' });
    expect(lineup.on('shift+space')).toEqual({ do: 'preview' });
  });

  it('do nothing on other rows', () => {
    const { lineup } = selecting(firefox);
    expect(lineup.on('mod+enter')).toBeNull();
    expect(lineup.on('mod+shift+c')).toBeNull();
    expect(lineup.on('shift+space')).toBeNull();
    expect(lineup.on('shift+enter')).toBeNull();
  });

  it('open a browser’s private window on Shift+Enter', () => {
    const browser = row('app', 'Chrome', { appId: 'chrome', privateWindow: 'Incognito' });
    expect(selecting(browser).lineup.on('shift+enter')).toEqual({
      do: 'launch',
      appId: 'chrome',
      window: 'private',
    });
  });

  it('open a search in AI Mode on Shift+Enter', async () => {
    const { state, lineup, type } = setup();
    await type(
      'why is the sky blue',
      web('why is the sky blue', row('remote', 'sky', { target: 'web' }))
    );
    const url = 'https://www.google.com/search?q=why%20is%20the%20sky%20blue&udm=50';
    expect(lineup.on('shift+enter')).toEqual({ do: 'open', url, clears: 'all' });
    // A suggestion asks its own text; with no row, the text in the box is asked.
    lineup.select(1);
    expect(lineup.on('shift+enter')).toMatchObject({ url: expect.stringContaining('q=sky&') });
    lineup.select(-1);
    state.query = 'why';
    expect(lineup.on('shift+enter')).toMatchObject({ url: expect.stringContaining('q=why&') });
  });

  it('leave a link alone on Shift+Enter', async () => {
    const { lineup, type } = setup();
    await type('example.com', response({ text: 'example.com', target: 'url' }));
    expect(lineup.selectedRow.value).toMatchObject({ kind: 'query', target: 'url' });
    expect(lineup.on('shift+enter')).toBeNull();
    lineup.select(-1);
    expect(lineup.on('shift+enter')).toBeNull();
  });
});

describe('the action menu', () => {
  it.each<[string, SuggestionRow, string[]]>([
    [
      'a running app',
      row('app', 'Chrome', {
        appId: 'chrome',
        privateWindow: 'Incognito',
        windows: [
          { handle: 11, title: 'Inbox' },
          { handle: 12, title: 'Docs' },
        ],
      }),
      [
        'Switch to Inbox',
        'Switch to Docs',
        'Open a new window',
        'Open Incognito window',
        'Close window',
        'Quit Chrome',
        'Set hotkey or alias…',
      ],
    ],
    ['an app', firefox, ['Open Firefox', 'Copy name', 'Set hotkey or alias…']],
    [
      'an app running without listed windows',
      row('app', 'Mail', { appId: 'mail', running: true }),
      ['Open Mail', 'Quit Mail', 'Copy name', 'Set hotkey or alias…'],
    ],
    [
      'a window',
      row('window', 'Inbox', { window: 11, appId: 'mail', hint: 'Mail' }),
      ['Switch', 'Close window', 'Quit Mail'],
    ],
    [
      'a file',
      row('file', 'notes.txt', { path: '/notes.txt' }),
      ['Open notes.txt', 'Preview', 'Show in Explorer', 'Copy path'],
    ],
    [
      'a settings page',
      row('setting', 'Wi-Fi', { settingId: 'wifi' }),
      ['Open Wi-Fi', 'Set hotkey or alias…'],
    ],
    ['an answer', row('answer', '84', { subtitle: '12 * 7' }), ['Copy answer']],
    [
      'the IP card',
      row('netCard', '192.168.1.5', { target: 'ip' }),
      ['Copy 192.168.1.5', 'Open Network', 'Run speed test'],
    ],
    [
      'the network card',
      row('netCard', 'Network', { target: 'network' }),
      ['Open Network', 'Run speed test'],
    ],
    [
      'a listening port',
      row('port', 'node', { portUse: port() }),
      [
        'Show in Resources',
        'Quit node',
        'Force quit node',
        'Copy process ID',
        'Open http://localhost:3000',
        'Copy command',
      ],
    ],
    [
      'a connection with no command to read',
      row('port', 'node', { portUse: port({ state: 'ESTABLISHED', command: '' }) }),
      ['Show in Resources', 'Quit node', 'Force quit node', 'Copy process ID'],
    ],
    [
      'a past search',
      row('history', 'cats', { target: 'web' }),
      ['Search Google', 'Copy link', 'Copy text'],
    ],
    [
      'a link',
      row('history', 'example.com', { target: 'url' }),
      ['Open link', 'Copy link', 'Copy text'],
    ],
    ['a view', row('view', 'Shell', { target: 'shell', query: '' }), ['Set hotkey or alias…']],
    ['a running timer', row('timerPending', 'tea', { query: '' }), []],
  ])('for %s', (_, item, labels) => {
    expect(selecting(item).menu()).toEqual(labels);
  });

  it('carries what each entry does', () => {
    const app = row('app', 'Chrome', {
      appId: 'chrome',
      privateWindow: 'Incognito',
      windows: [{ handle: 11, title: 'Inbox' }],
    });
    expect(selecting(app).lineup.actions.value).toEqual([
      { label: 'Switch to Inbox', action: { do: 'switch', handle: 11 } },
      { label: 'Open a new window', action: { do: 'launch', appId: 'chrome', window: 'new' } },
      {
        label: 'Open Incognito window',
        keys: 'shift+enter',
        action: { do: 'launch', appId: 'chrome', window: 'private' },
      },
      { label: 'Close window', action: { do: 'closeWindow', handle: 11 } },
      { label: 'Quit Chrome', action: { do: 'quitApp', appId: 'chrome', name: 'Chrome' } },
      {
        label: 'Set hotkey or alias…',
        action: { do: 'bind', target: 'app:chrome', label: 'Chrome' },
      },
    ]);

    const file = row('file', 'notes.txt', { path: '/notes.txt' });
    expect(selecting(file).lineup.actions.value).toEqual([
      { label: 'Open notes.txt', action: { do: 'file', path: '/notes.txt' } },
      { label: 'Preview', action: { do: 'preview' } },
      { label: 'Show in Explorer', action: { do: 'reveal', path: '/notes.txt' } },
      { label: 'Copy path', action: { do: 'copy', text: '/notes.txt' } },
    ]);

    const use = port();
    const listed = selecting(row('port', 'node', { portUse: use })).lineup.actions.value;
    expect(listed[0]).toEqual({
      label: 'Show in Resources',
      keys: 'enter',
      action: { do: 'showProcess', pid: 4242 },
    });
    expect(listed.slice(3)).toEqual([
      { label: 'Copy process ID', action: { do: 'copy', text: '4242' } },
      {
        label: 'Open http://localhost:3000',
        action: { do: 'open', url: 'http://localhost:3000', clears: 'all' },
      },
      { label: 'Copy command', action: { do: 'copy', text: 'node server.js' } },
    ]);
  });

  it('keeps a copied calculation, as Enter does', () => {
    const answer = row('answer', '84', { subtitle: '12 * 7', icon: 'glyph:calculator' });
    expect(selecting(answer).lineup.actions.value[0].action).toEqual({
      do: 'copy',
      text: '84',
      remember: { question: '12 * 7', answer: '84' },
    });
  });

  // Enter on a meeting clears the text once the link opens; Join in the menu leaves it.
  it('joins a meeting without clearing the text, and copies its link or details', async () => {
    const { lineup, type } = setup({ agenda: agenda(meeting()) });
    await type('agenda', web('agenda'));
    expect(lineup.actions.value).toEqual([
      {
        label: 'Join',
        keys: 'enter',
        action: { do: 'open', url: 'https://meet.example/abc', clears: 'nothing' },
      },
      { label: 'Copy link', action: { do: 'copy', text: 'https://meet.example/abc' } },
      {
        label: 'Copy details',
        action: { do: 'copy', text: expect.stringContaining('Design review') },
      },
    ]);
  });

  // A bookmark has no entries of its own, so it gets the search row's: its link is
  // searched for, and "Copy link" copies that search.
  it('treats a bookmark as text to search', () => {
    const bookmark = row('bookmark', 'News', { query: 'https://news.example' });
    expect(selecting(bookmark).lineup.actions.value).toEqual([
      {
        label: 'Search Google',
        action: { do: 'run', text: 'https://news.example', interpret: false },
      },
      {
        label: 'Copy link',
        action: {
          do: 'copy',
          text: 'https://www.google.com/search?q=https%3A%2F%2Fnews.example',
        },
      },
      { label: 'Copy text', action: { do: 'copy', text: 'https://news.example' } },
      {
        label: 'Set hotkey or alias…',
        action: { do: 'bind', target: 'bookmark:https://news.example', label: 'News' },
      },
    ]);
  });

  it('says "Change" for a row that already has a hotkey or alias', () => {
    const binding: Binding = {
      target: 'app:firefox',
      label: 'Firefox',
      hotkey: 'ctrl+alt+f',
      alias: '',
      direct: false,
    };
    const { menu } = selecting(firefox, { snapshot: snapshot({ bindings: [binding] }) });
    expect(menu()).toEqual(['Open Firefox', 'Copy name', 'Change hotkey or alias…']);
  });

  it('offers to close the preview while it is open', () => {
    const file = row('file', 'notes.txt', { path: '/notes.txt' });
    const { menu } = selecting(file, { previewing: true });
    expect(menu()[1]).toBe('Close preview');
  });

  it('acts on the typed text when no row is selected', async () => {
    const { state, lineup, menu } = setup();
    expect(menu()).toEqual([]);
    state.query = ' cats ';
    expect(lineup.actions.value).toEqual([
      { label: 'Search Google', action: { do: 'run', text: 'cats', interpret: false } },
      {
        label: 'Copy link',
        action: { do: 'copy', text: 'https://www.google.com/search?q=cats' },
      },
      { label: 'Copy text', action: { do: 'copy', text: 'cats' } },
    ]);
    lineup.show(response({ text: 'example.com', target: 'url' }), 'example.com');
    lineup.select(-1);
    state.query = 'example.com';
    expect(lineup.actions.value.slice(0, 2)).toEqual([
      { label: 'Open link', action: { do: 'run', text: 'example.com', interpret: false } },
      { label: 'Copy link', action: { do: 'copy', text: 'example.com' } },
    ]);
  });
});

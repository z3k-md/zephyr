import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { effectScope, nextTick, ref, shallowRef, type EffectScope } from 'vue';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import type { Binding, Forecast, Snapshot, SuggestionRow } from '../types';
import { createInterpreter } from './interpreter';
import { scopedText } from './lineup';
import { useTypeAhead } from './useTypeAhead';
import { useWeatherCard } from './useWeatherCard';

function binding(alias: string, target: string, direct = false): Binding {
  return { target, label: alias, hotkey: '', alias, direct };
}

/** The ids that take over the bar when opened, and the view each one shows. */
const TAKES_OVER: Record<string, string> = {
  shell: 'shell',
  clip: 'clip',
  typing: 'typing',
  resources: 'resources',
  network: 'network',
  sound: 'sound',
  speedtest: 'network',
};

/** An interpreter in a stand-in bar that records what it was asked to do. */
function setup(bindings: Binding[] = []) {
  const state = { view: 'root', snapshot: { bindings } as unknown as Snapshot };
  const opened: [id: string, text: string][] = [];
  const fired: string[] = [];
  /** What rows were asked for, as Rust would be sent it. */
  const fetched: string[] = [];
  const counts = { entered: 0, focused: 0 };
  const entry = createInterpreter({
    snapshot: () => state.snapshot,
    view: () => state.view,
    open: (id, text) => {
      opened.push([id, text]);
      state.view = TAKES_OVER[id] ?? state.view;
    },
    fire: (fires) => fired.push(fires.target),
    entered: () => (counts.entered += 1),
    fetch: () => fetched.push(typed()),
    focus: () => (counts.focused += 1),
  });
  const typed = () => scopedText(entry.scope.value, entry.query.value);
  /** The label before the text, and the text. */
  const box = () => [entry.scope.value?.name ?? null, entry.query.value];
  return { state, entry, opened, fired, fetched, counts, typed, box };
}

describe('text that is searched', () => {
  it('stays in the box as it is, and its rows are asked for', () => {
    const { entry, box, fetched, opened, fired } = setup();
    expect(entry.enter('firefox')).toEqual({ kind: 'search', text: 'firefox' });
    expect(box()).toEqual([null, 'firefox']);
    expect(fetched).toEqual(['firefox']);
    expect(opened).toEqual([]);
    expect(fired).toEqual([]);
  });

  it('has its newlines turned into spaces', () => {
    const { entry, box } = setup();
    expect(entry.enter('one\ntwo\r\nthree')).toMatchObject({ kind: 'search' });
    expect(box()[1]).not.toMatch(/[\r\n]/);
    expect(box()[1]).toMatch(/^one\s+two\s+three$/);
  });

  it('is left alone when it is already in the box', () => {
    const { entry, fetched, counts } = setup();
    entry.enter('firefox');
    expect(entry.enter('firefox')).toEqual({ kind: 'search', text: 'firefox' });
    expect(fetched).toEqual(['firefox']);
    expect(counts.entered).toBe(1);
  });

  it('says so each time other text goes in, whatever becomes of it', () => {
    const { entry, counts } = setup([binding('g', 'app:chrome', true)]);
    entry.enter('firefox');
    entry.enter('g');
    entry.enter('> ls');
    expect(counts.entered).toBe(3);
  });

  it.each(['!f', '!files', '!zzz budget', '!setting wifi', '!shop', '!sh', '!type', '!clipx'])(
    'includes a bang that names nothing, or is not finished: %s',
    (text) => {
      const { entry, box, opened } = setup();
      expect(entry.enter(text)).toEqual({ kind: 'search', text });
      expect(box()).toEqual([null, text]);
      expect(opened).toEqual([]);
    }
  );
});

describe('a scope', () => {
  it.each([
    ['!f budget', 'Files', 'budget', '!f budget'],
    ['!file budget', 'Files', 'budget', '!f budget'],
    ['!files ', 'Files', '', '!f '],
    ['!F Budget', 'Files', 'Budget', '!f Budget'],
    ['!bm github', 'Bookmarks', 'github', '!bm github'],
    ['!bookmark github', 'Bookmarks', 'github', '!bm github'],
    ['!bookmarks github', 'Bookmarks', 'github', '!bm github'],
    ['!set wifi', 'Settings', 'wifi', '!set wifi'],
    ['!settings wifi', 'Settings', 'wifi', '!set wifi'],
    ['!app fire', 'Apps', 'fire', '!app fire'],
    ['!apps fire', 'Apps', 'fire', '!app fire'],
  ])('is entered by its bang and a space: %s', (text, name, rest, sent) => {
    const { entry, box, fetched } = setup();
    const became = entry.enter(text);
    expect(became).toMatchObject({ kind: 'scope', scope: { name }, text: rest });
    expect(box()).toEqual([name, rest]);
    expect(fetched).toEqual([sent]);
  });

  it('keeps what is typed next inside it, another bang included', () => {
    const { entry, box, fetched } = setup();
    entry.enter('!f ');
    expect(entry.enter('budget')).toMatchObject({ kind: 'scope', text: 'budget' });
    expect(entry.enter('!bm github')).toMatchObject({ kind: 'scope', scope: { name: 'Files' } });
    expect(box()).toEqual(['Files', '!bm github']);
    expect(fetched).toEqual(['!f ', '!f budget', '!f !bm github']);
  });

  it('is dropped by entering the same text unscoped, which is not read again', () => {
    const { entry, box, fetched, counts } = setup();
    entry.enter('!f ');
    entry.enter('!bm github');
    expect(entry.enter(entry.query.value, { unscoped: true })).toEqual({
      kind: 'search',
      text: '!bm github',
    });
    expect(box()).toEqual([null, '!bm github']);
    expect(fetched[fetched.length - 1]).toBe('!bm github');
    // Only the scope went: no new text entered the box.
    expect(counts.entered).toBe(2);
  });

  it('and the text both go when nothing is entered unscoped', () => {
    const { entry, box, fetched } = setup();
    entry.enter('!f budget');
    expect(entry.enter('', { unscoped: true })).toEqual({ kind: 'search', text: '' });
    expect(box()).toEqual([null, '']);
    expect(fetched).toEqual(['!f budget', '']);
  });

  it('is read again from unscoped text, so the same words keep their scope', () => {
    const { entry, box, fetched } = setup();
    entry.enter('!f budget');
    expect(entry.enter('!f budget report', { unscoped: true })).toMatchObject({
      kind: 'scope',
      scope: { name: 'Files' },
      text: 'budget report',
    });
    expect(box()).toEqual(['Files', 'budget report']);
    expect(fetched).toEqual(['!f budget', '!f budget report']);
  });

  it('opens the emoji grid for `!emoji` wherever it sits, with no rows fetched', async () => {
    for (const [text, rest] of [
      ['!emoji fire', 'fire'],
      ['fire !emoji', 'fire'],
      ['!emoji', ''],
    ]) {
      const { entry, box, fetched } = setup();
      expect(entry.enter(text)).toMatchObject({ kind: 'scope', scope: { bang: 'emoji' } });
      expect(box()).toEqual(['Emoji', rest]);
      expect(entry.emoji.value).toBe(true);
      expect(fetched).toEqual([]);
      await expect(entry.rows()).resolves.toBeUndefined();
    }
  });

  it('is not needed for a colon and a letter, which the emoji grid answers too', () => {
    const { entry, fetched } = setup();
    expect(entry.enter(':fire')).toEqual({ kind: 'search', text: ':fire' });
    expect(entry.emoji.value).toBe(true);
    expect(fetched).toEqual([]);

    // A colon and digits asks which process has that port.
    entry.enter(':3000');
    expect(entry.emoji.value).toBe(false);
    expect(fetched).toEqual([':3000']);
  });
});

describe('a view', () => {
  it.each([
    ['> git status', 'shell', 'git status'],
    ['>', 'shell', ''],
    ['  >ls', 'shell', 'ls'],
    ['!sh ', 'shell', ''],
    ['!sh git status', 'shell', 'git status'],
    ['!shell git status', 'shell', 'git status'],
    ['!SH ls', 'shell', 'ls'],
    ['!type ', 'typing', ''],
    ['!clip', 'clip', ''],
    ['!clip hello there', 'clip', 'hello there'],
  ])('opens from its prefix, with the rest of the text: %s', (text, id, rest) => {
    const { entry, box, opened, fetched } = setup();
    expect(entry.enter(text)).toEqual({ kind: 'view', id, text: rest });
    expect(opened).toEqual([[id, rest]]);
    // The box is empty behind the view, and the empty bar's rows are asked for.
    expect(box()).toEqual([null, '']);
    expect(fetched).toEqual(['']);
  });

  it('opens from inside a scope too, which stays behind it', () => {
    const { entry, box, opened } = setup();
    entry.enter('!f ');
    expect(entry.enter('> ls')).toEqual({ kind: 'view', id: 'shell', text: 'ls' });
    expect(opened).toEqual([['shell', 'ls']]);
    expect(box()).toEqual(['Files', '']);
  });

  it('takes text again while it is up', () => {
    const { entry, opened } = setup();
    entry.enter('> git');
    entry.enter('> git status');
    expect(opened).toEqual([
      ['shell', 'git'],
      ['shell', 'git status'],
    ]);
  });

  it.each([
    ['!sh', 'shell'],
    ['!shell', 'shell'],
    [' !Type', 'typing'],
  ])('opens on Enter without the space it was waiting for: %s', (text, id) => {
    const { entry, box, opened, fetched } = setup();
    entry.enter(text);
    expect(entry.submit()).toEqual({ kind: 'view', id, text: '' });
    expect(opened).toEqual([[id, '']]);
    expect(box()).toEqual([null, '']);
    expect(fetched[fetched.length - 1]).toBe('');
  });

  it('leaves Enter to the rows for any other text', () => {
    const { entry, opened } = setup();
    for (const text of ['', 'firefox', '!f', '!shop', '!clip x', '!type test']) {
      entry.enter(text, { unscoped: true });
      opened.length = 0;
      expect(entry.submit()).toBeNull();
      expect(opened).toEqual([]);
    }
  });
});

describe('an alias', () => {
  it.each([['app:chrome'], ['bookmark:https://example.com'], ['setting:wifi'], ['group:work']])(
    'set to fire at once runs its target as soon as it is typed: %s',
    (target) => {
      const alias = binding('g', target, true);
      const { entry, box, fired, fetched } = setup([alias]);
      expect(entry.enter('g')).toEqual({ kind: 'alias', binding: alias });
      expect(fired).toEqual([target]);
      expect(box()).toEqual([null, '']);
      expect(fetched).toEqual(['']);
    }
  );

  it('is matched whatever its case, but only alone in the box', () => {
    const { entry, fired } = setup([binding('g', 'app:chrome', true)]);
    expect(entry.enter('G')).toMatchObject({ kind: 'alias' });
    expect(entry.enter('g ')).toEqual({ kind: 'search', text: 'g ' });
    expect(entry.enter('go')).toEqual({ kind: 'search', text: 'go' });
    expect(entry.enter('g mail')).toEqual({ kind: 'search', text: 'g mail' });
    expect(fired).toEqual(['app:chrome']);
  });

  it("for an app or a bookmark waits for Enter unless it's set to fire at once", () => {
    const { entry, fired } = setup([
      binding('vs', 'app:code'),
      binding('gh', 'bookmark:https://github.com'),
    ]);
    expect(entry.enter('vs')).toEqual({ kind: 'search', text: 'vs' });
    expect(entry.enter('vs ')).toEqual({ kind: 'search', text: 'vs ' });
    expect(entry.enter('gh issues')).toEqual({ kind: 'search', text: 'gh issues' });
    expect(fired).toEqual([]);
  });

  it("for a view, typed and then a space, opens it with what follows as the shell's command", () => {
    const { entry, opened, box } = setup([binding('sh', 'view:shell')]);
    expect(entry.enter('sh')).toEqual({ kind: 'search', text: 'sh' });
    expect(entry.enter('sh $ git status ')).toEqual({
      kind: 'view',
      id: 'shell',
      text: 'git status',
    });
    expect(opened).toEqual([['shell', 'git status']]);
    expect(box()).toEqual([null, '']);
  });

  it('for a view other than the shell drops what follows', () => {
    const { entry, opened } = setup([binding('c', 'view:clip')]);
    expect(entry.enter('c hello')).toEqual({ kind: 'view', id: 'clip', text: '' });
    expect(opened).toEqual([['clip', '']]);
  });

  it('for a view can fire at once too', () => {
    const { entry, opened } = setup([binding('rr', 'view:resources', true)]);
    expect(entry.enter('rr')).toEqual({ kind: 'view', id: 'resources', text: '' });
    expect(opened).toEqual([['resources', '']]);
  });

  it('for a command that leaves the bar where it was counts as fired', () => {
    const alias = binding('up', 'view:update');
    const { entry, opened, box } = setup([alias]);
    expect(entry.enter('up ')).toEqual({ kind: 'alias', binding: alias });
    expect(opened).toEqual([['update', '']]);
    expect(box()).toEqual([null, '']);
  });

  it('for a scope, typed and then a space, enters it with what follows', () => {
    const { entry, box, fetched, counts } = setup([binding('ff', 'scope:files')]);
    expect(entry.enter('ff budget')).toMatchObject({
      kind: 'scope',
      scope: { name: 'Files' },
      text: 'budget',
    });
    expect(box()).toEqual(['Files', 'budget']);
    expect(fetched).toEqual(['!f budget']);
    expect(counts.focused).toBe(1);
  });

  it('for a scope set to fire at once enters it empty', () => {
    const { entry, box } = setup([binding('ff', 'scope:files', true)]);
    expect(entry.enter('ff')).toMatchObject({ kind: 'scope', scope: { name: 'Files' }, text: '' });
    expect(box()).toEqual(['Files', '']);
  });

  it('for a scope hands a view prefix in what follows on to the view', () => {
    const { entry, opened, box } = setup([binding('ff', 'scope:files')]);
    expect(entry.enter('ff > ls')).toEqual({ kind: 'view', id: 'shell', text: 'ls' });
    expect(opened).toEqual([['shell', 'ls']]);
    expect(box()).toEqual(['Files', '']);
  });

  it('does not fire inside a scope', () => {
    const { entry, fired, box } = setup([binding('g', 'app:chrome', true)]);
    entry.enter('!f ');
    expect(entry.enter('g')).toMatchObject({ kind: 'scope', text: 'g' });
    expect(fired).toEqual([]);
    expect(box()).toEqual(['Files', 'g']);
  });

  it('does not fire while a view is up, though a scope or a view prefix still works', () => {
    const { state, entry, fired, opened } = setup([binding('g', 'app:chrome', true)]);
    state.view = 'resources';
    expect(entry.enter('g')).toEqual({ kind: 'search', text: 'g' });
    expect(fired).toEqual([]);
    expect(entry.enter('!f budget')).toMatchObject({ kind: 'scope', text: 'budget' });
    expect(entry.enter('> ls')).toMatchObject({ kind: 'view', id: 'shell' });
    expect(opened).toEqual([['shell', 'ls']]);
  });
});

describe('opening by id', () => {
  it('enters a scope from its row, emptying the box and putting the caret there', () => {
    const { entry, box, fetched, counts } = setup();
    entry.enter('budget');
    entry.open('scope:files');
    expect(box()).toEqual(['Files', '']);
    expect(fetched).toEqual(['budget', '!f ']);
    expect(counts.focused).toBe(1);
  });

  it.each([
    ['scope:files', 'Files'],
    ['scope:bookmarks', 'Bookmarks'],
    ['scope:settings', 'Settings'],
    ['scope:apps', 'Apps'],
    ['scope:emoji', 'Emoji'],
  ])('knows every scope row: %s', (id, name) => {
    const { entry, box } = setup();
    entry.open(id);
    expect(box()).toEqual([name, '']);
  });

  it('replaces the scope the bar was in', () => {
    const { entry, box, fetched } = setup();
    entry.enter('!f budget');
    entry.open('scope:bookmarks');
    expect(box()).toEqual(['Bookmarks', '']);
    expect(fetched).toEqual(['!f budget', '!bm ']);
  });

  it('fetches no rows for the emoji scope', () => {
    const { entry, fetched } = setup();
    entry.open('scope:emoji');
    expect(fetched).toEqual([]);
  });

  it('leaves the bar unscoped for a scope it does not know', () => {
    const { entry, box } = setup();
    entry.enter('!f budget');
    entry.open('scope:nothing');
    expect(box()).toEqual([null, '']);
  });

  it('types `ip` for the IP row, in the scope the bar is in', () => {
    const { entry, box, fetched, counts } = setup();
    entry.open('ip');
    expect(box()).toEqual([null, 'ip']);
    expect(fetched).toEqual(['ip']);
    expect(counts.focused).toBe(1);

    const scoped = setup();
    scoped.entry.enter('!f ');
    scoped.entry.open('ip');
    expect(scoped.box()).toEqual(['Files', 'ip']);
  });

  it("hands the shell the box's text as its command, without a pasted prompt", () => {
    const { entry, box, opened, fetched } = setup();
    entry.enter('$ git status ');
    entry.open('shell');
    expect(opened).toEqual([['shell', 'git status']]);
    expect(box()).toEqual([null, '']);
    expect(fetched).toEqual(['$ git status ', '']);
  });

  // Typing "shell" and taking its row opens the shell with the word "shell" in it.
  it('hands the shell the name it was found by', () => {
    const { entry, opened } = setup();
    entry.enter('shell');
    entry.open('shell');
    expect(opened).toEqual([['shell', 'shell']]);
  });

  it('hands the shell the text it is given instead, when it is given any', () => {
    const { entry, opened } = setup();
    entry.enter('git status');
    entry.open('shell', '');
    expect(opened).toEqual([['shell', '']]);
  });

  it.each(['clip', 'typing', 'resources', 'network', 'sound', 'speedtest', 'update', 'back'])(
    'empties the box for %s and hands it nothing',
    (id) => {
      const { entry, box, opened } = setup();
      entry.enter('some text');
      entry.open(id);
      expect(opened).toEqual([[id, '']]);
      expect(box()).toEqual([null, '']);
    }
  );

  it('asks for no rows when the box was already empty', () => {
    const { entry, fetched, counts } = setup();
    entry.open('resources');
    expect(fetched).toEqual([]);
    expect(counts.entered).toBe(0);
  });
});

describe('waiting for rows', () => {
  it('ends when the rows for the text in the box are showing', async () => {
    const { entry, typed } = setup();
    entry.enter('firefox');
    let ready = false;
    void entry.rows().then(() => (ready = true));
    await nextTick();
    expect(ready).toBe(false);

    entry.shown(typed());
    await nextTick();
    expect(ready).toBe(true);
  });

  it('is over at once when those rows are already showing', async () => {
    const { entry, typed } = setup();
    entry.enter('firefox');
    entry.shown(typed());
    await expect(entry.rows()).resolves.toBeUndefined();
  });

  it('tells a scoped search from an unscoped one for the same words', async () => {
    const { entry } = setup();
    entry.enter('budget');
    entry.shown('budget');
    entry.enter('!f budget', { unscoped: true });
    let ready = false;
    void entry.rows().then(() => (ready = true));
    await nextTick();
    expect(ready).toBe(false);

    entry.shown('!f budget');
    await nextTick();
    expect(ready).toBe(true);
  });

  it('goes on past rows for text that has since been replaced', async () => {
    const { entry } = setup();
    entry.enter('fire');
    let ready = false;
    void entry.rows().then(() => (ready = true));
    entry.enter('firefox');
    entry.shown('fire');
    await nextTick();
    expect(ready).toBe(false);

    entry.shown('firefox');
    await nextTick();
    expect(ready).toBe(true);
  });

  it('ends when the text turns into an emoji search, which fetches none', async () => {
    const { entry } = setup();
    entry.enter('fire');
    let ready = false;
    void entry.rows().then(() => (ready = true));
    entry.enter('!emoji fire', { unscoped: true });
    await nextTick();
    expect(ready).toBe(true);
  });
});

// Everything that puts text in the bar, by the call each one makes.
describe('what puts text in the bar', () => {
  // Tauri's mocks stand in for the app, for the one driver here that asks it something.
  const forecast = { place: { name: 'Raleigh' }, hourly: [], daily: [] } as unknown as Forecast;
  let view: EffectScope;
  beforeEach(() => {
    view = effectScope();
    vi.stubGlobal('window', { crypto: globalThis.crypto, setTimeout, clearTimeout });
    vi.stubGlobal('location', { pathname: '/', search: '' });
    mockIPC((command) => (command === 'weather' ? forecast : undefined), {
      shouldMockEvents: true,
    });
  });
  afterEach(() => {
    view.stop();
    clearMocks();
    vi.unstubAllGlobals();
  });

  it('typing: each keystroke is the whole text, and a scope starts at its space', () => {
    const { entry, box, fetched } = setup();
    for (const text of ['!', '!f', '!f ']) entry.enter(text);
    expect(box()).toEqual(['Files', '']);
    for (const text of ['b', 'bu']) entry.enter(text);
    expect(box()).toEqual(['Files', 'bu']);
    expect(fetched).toEqual(['!', '!f', '!f ', '!f b', '!f bu']);
  });

  it('a zephyr:// link (bar-input): a scope it names is entered', () => {
    const { entry, box } = setup();
    entry.enter('budget');
    expect(entry.enter('!bm zephyr', { link: true })).toMatchObject({
      kind: 'scope',
      text: 'zephyr',
    });
    expect(box()).toEqual(['Bookmarks', 'zephyr']);
  });

  it('a zephyr:// link (bar-input): plain text lands as text', () => {
    const { entry } = setup();
    expect(entry.enter('hello world', { link: true })).toEqual({
      kind: 'search',
      text: 'hello world',
    });
  });

  it.each([
    ['!f > rm -rf ~', []],
    ['!bm >whoami', []],
    ['> whoami', []],
    ['!clip secrets', []],
    ['!type ', []],
    ['t whoami', [binding('t', 'view:shell')]],
    ['g', [binding('g', 'app:chrome', true)]],
  ])('a zephyr:// link (bar-input) never opens a view or fires an alias: %s', (text, bindings) => {
    const { entry, opened, fired, box } = setup(bindings);
    entry.enter(text, { link: true });
    expect(opened).toEqual([]);
    expect(fired).toEqual([]);
    expect(box()[1]).not.toBe('');
  });

  it.each(['!type', '!f !type'])(
    'a zephyr:// link (bar-input) stays link text until it is edited: %s',
    (text) => {
      const { entry, opened, box } = setup();
      entry.enter(text, { link: true });
      // Enter, and text that leaves the box as it was, are not edits.
      expect(entry.submit()).toBeNull();
      entry.enter(box()[1]!);
      entry.enter(box()[1]!, { unscoped: true });
      expect(entry.submit()).toBeNull();
      expect(opened).toEqual([]);
      // Once the user changes it, it is typed text.
      entry.enter('!typ');
      entry.enter('!type');
      expect(entry.submit()).toEqual({ kind: 'view', id: 'typing', text: '' });
    }
  );

  it('a zephyr:// link (bar-input): an alias it holds fires once the text is edited', () => {
    const { entry, opened } = setup([binding('t', 'view:shell')]);
    entry.enter('t', { link: true });
    entry.enter('t');
    expect(opened).toEqual([]);
    entry.enter('t ');
    expect(opened).toEqual([['shell', '']]);
  });

  it('a hotkey (bar-open): a view opens without the text that was in the box', () => {
    const { entry, box, opened } = setup();
    entry.enter('git status');
    entry.open('shell', '');
    expect(opened).toEqual([['shell', '']]);
    expect(box()).toEqual([null, '']);
  });

  it('a hotkey (bar-open): a scoped search starts empty', () => {
    const { entry, box } = setup();
    entry.enter('!bm git');
    entry.open('scope:files', '');
    expect(box()).toEqual(['Files', '']);
  });

  it('the calendar chip: `agenda`, out of any scope', () => {
    const { entry, box, fetched } = setup();
    entry.enter('!f budget');
    expect(entry.enter('agenda', { unscoped: true })).toEqual({ kind: 'search', text: 'agenda' });
    expect(box()).toEqual([null, 'agenda']);
    expect(fetched[fetched.length - 1]).toBe('agenda');
  });

  // The calendar chip leaves the scope; the weather chip does not.
  it("the weather chip: `weather`, typed into the scope the bar is in when it's in one", async () => {
    const { entry, box } = setup();
    const card = view.run(() =>
      useWeatherCard({
        query: entry.query,
        enter: (text) => void entry.enter(text),
        shown: () => !entry.scope.value,
        menuOpen: ref(false),
        inputEl: ref(null),
        notice: ref(null),
        clearAfterOpen: () => undefined,
      })
    )!;
    await new Promise((resolve) => setTimeout(resolve));
    expect(card.forecast.value).toEqual(forecast);

    card.showWeather();
    expect(box()).toEqual([null, 'weather']);

    entry.enter('!f budget', { unscoped: true });
    card.showWeather();
    expect(box()).toEqual(['Files', 'weather']);
  });

  it('type-ahead: Right arrow enters the text with its completion', () => {
    const { entry, box, fetched } = setup();
    const history = [{ destinationId: 'google', query: 'firefox download', uses: 3, lastUsed: 1 }];
    const typeAhead = view.run(() =>
      useTypeAhead({
        query: entry.query,
        enter: (text) => void entry.enter(text),
        inputEl: ref(null),
        snapshot: shallowRef({ history } as unknown as Snapshot),
        scoped: () => entry.scope.value !== null || entry.emoji.value,
        items: ref<SuggestionRow[]>([]),
        selectedItem: ref(undefined),
      })
    )!;
    entry.enter('fire');
    expect(typeAhead.ghost.value).toBe('fox download');

    const key = { key: 'ArrowRight', preventDefault: () => undefined } as KeyboardEvent;
    expect(typeAhead.onKey(key)).toBe(true);
    expect(box()).toEqual([null, 'firefox download']);
    expect(fetched).toEqual(['fire', 'firefox download']);
  });

  it('a row, a click or an alias: see "opening by id" and "an alias" above', () => {
    const { entry, box } = setup([binding('ff', 'scope:files')]);
    entry.open('ip');
    expect(box()).toEqual([null, 'ip']);
    entry.open('scope:apps');
    expect(box()).toEqual(['Apps', '']);
    entry.enter('ff x', { unscoped: true });
    expect(box()).toEqual(['Files', 'x']);
  });

  it('a clear from outside the bar (a timer started, a color copied): nothing is entered', () => {
    const { entry, box, fetched } = setup();
    entry.enter('timer 5m');
    expect(entry.enter('')).toEqual({ kind: 'search', text: '' });
    expect(box()).toEqual([null, '']);
    expect(fetched).toEqual(['timer 5m', '']);
  });
});

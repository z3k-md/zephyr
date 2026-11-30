import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { effectScope, ref, type EffectScope } from 'vue';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import type { Binding, Snapshot, SuggestionRow, SuggestResponse } from '../types';
import { googleUrl } from './google';
import { createInterpreter } from './interpreter';
import { createLineup, scopedText, type RowAction } from './lineup';
import { useVoice } from './useVoice';

// Spoken commands from the mic to what the bar is asked to do. Tauri's mocks stand in for
// the app's events; the interpreter and the lineup are the real ones, in a stand-in bar that
// answers each fetch the way Rust would and records what it is told to carry out.

let commands: string[] = [];
let views: EffectScope[] = [];
beforeEach(() => {
  commands = [];
  vi.stubGlobal('window', { crypto: globalThis.crypto });
  vi.stubGlobal('location', { pathname: '/', search: '' });
  mockIPC(
    (command) => {
      commands.push(command);
      return undefined;
    },
    { shouldMockEvents: true }
  );
});
afterEach(() => {
  for (const view of views) view.stop();
  views = [];
  vi.useRealTimers();
  clearMocks();
  vi.unstubAllGlobals();
});

const settled = () => new Promise((resolve) => setTimeout(resolve));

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

/** A search that goes to the web, so its own row leads and takes Enter. */
function web(text: string, ...items: SuggestionRow[]): SuggestResponse {
  return response({ text, target: 'web', items });
}

/** A search an app answers outright: its row leads, and there is no web row. */
function app(text: string, appId: string): SuggestResponse {
  const item = row('app', text, { appId, section: 'apps' });
  return response({ text, items: [item], preselect: 0 });
}

const TAKES_OVER = ['shell', 'clip', 'typing', 'resources', 'network', 'sound'];

/** The bar with its voice code mounted, once the app is sending the hold's events. */
async function mount(options: { bindings?: Binding[]; answers?: boolean } = {}) {
  const state = { view: 'root' };
  const snapshot = {
    clipboard: { enabled: true, shortcut: '' },
    notesShortcut: '',
    viewOpens: [],
    launchGroups: [],
    bindings: options.bindings ?? [],
    power: null,
    timers: [],
  } as unknown as Snapshot;
  /** What Rust would answer for each text it is sent; anything else is a web search. */
  const replies: Record<string, SuggestResponse> = {};
  const performed: RowAction[] = [];
  const opened: [id: string, text: string][] = [];
  const fired: string[] = [];
  const entered: string[] = [];
  const log = { began: 0, cancelled: 0 };
  const notice = ref<string | null>(null);
  let fetches = 0;

  const typed = () => scopedText(entry.scope.value, entry.query.value);
  const entry = createInterpreter({
    snapshot: () => snapshot,
    view: () => state.view,
    open: (id, text) => {
      opened.push([id, text]);
      if (TAKES_OVER.includes(id)) state.view = id;
    },
    fire: (binding) => fired.push(binding.target),
    entered: () => undefined,
    // The rows arrive a moment later, unless newer text has asked since.
    fetch: () => {
      const mine = ++fetches;
      const asked = typed();
      if (options.answers === false) return;
      setTimeout(() => {
        if (mine !== fetches) return;
        lineup.show(replies[asked] ?? web(asked), entry.query.value);
        entry.shown(asked);
      });
    },
    focus: () => undefined,
  });
  const lineup = createLineup({
    snapshot: () => snapshot,
    now: () => 0,
    query: () => entry.query.value,
    scope: () => entry.scope.value,
    parkedName: () => '',
    power: () => null,
    agenda: () => null,
    pastAnswers: () => [],
    covered: () => state.view === 'root' && entry.emoji.value,
    previewing: () => false,
  });

  const view = effectScope();
  views.push(view);
  const voice = view.run(() =>
    useVoice({
      entry,
      lineup,
      perform: (action) => {
        if (action) performed.push(action);
      },
      enterInView: async (stale) => {
        if (!stale()) entered.push(state.view === 'root' ? 'emoji' : state.view);
      },
      shortcut: () => 'ctrl+alt+space',
      notice,
      began: () => {
        log.began += 1;
        state.view = 'root';
        entry.enter('', { unscoped: true });
        lineup.select(-1);
      },
      cancel: () => {
        log.cancelled += 1;
        entry.enter('', { unscoped: true });
      },
    })
  )!;
  await settled();

  /** The label before the text, and the text. */
  const box = () => [entry.scope.value?.name ?? null, entry.query.value];
  /** Holds the shortcut, says `text`, and lets go. Back once the words have been dealt with. */
  async function say(text: string) {
    await emit('voice-state', { state: 'listening', modelReady: true });
    await emit('voice-state', { state: 'finishing', modelReady: true });
    await emit('voice-final', { text, cancelled: false });
    await emit('voice-state', { state: 'idle', modelReady: true });
    for (let turn = 0; turn < 20 && voice.phase.value !== 'idle'; turn += 1) await settled();
    expect(voice.phase.value).toBe('idle');
  }
  return { state, replies, performed, opened, fired, entered, log, notice, voice, entry, box, say };
}

describe('words with no command', () => {
  it('wait in the box for Enter, like typed text', async () => {
    const bar = await mount();
    await bar.say('Flights to Denver.');
    expect(bar.box()).toEqual([null, 'Flights to Denver']);
    expect(bar.performed).toEqual([]);
    expect(bar.voice.hint.value).toBe('');
  });

  it('show in the box while they are still being spoken', async () => {
    const bar = await mount();
    await emit('voice-state', { state: 'listening', modelReady: true });
    await emit('voice-partial', { text: 'open fire' });
    expect(bar.box()).toEqual([null, 'fire']);
    expect(bar.voice.hint.value).toBe('Open');

    await emit('voice-partial', { text: 'file bud' });
    expect(bar.box()).toEqual(['Files', 'bud']);
    expect(bar.voice.hint.value).toBe('');

    // The scope word is read again each time, not typed behind the label.
    await emit('voice-partial', { text: 'file budget search' });
    expect(bar.box()).toEqual(['Files', 'budget']);
    expect(bar.voice.hint.value).toBe('Google');
    expect(bar.performed).toEqual([]);
  });

  it('start from the main bar, cleared', async () => {
    const bar = await mount();
    bar.state.view = 'resources';
    bar.entry.enter('!f old text');
    await bar.say('firefox');
    expect(bar.log.began).toBe(1);
    expect(bar.state.view).toBe('root');
    expect(bar.box()).toEqual([null, 'firefox']);
  });
});

describe('a scope word first', () => {
  it.each([
    ['file budget', 'Files', 'budget'],
    ['Files my taxes.', 'Files', 'my taxes'],
    ['app Firefox', 'Apps', 'Firefox'],
    ['bookmark github', 'Bookmarks', 'github'],
    ['setting bluetooth', 'Settings', 'bluetooth'],
    ['emoji fire', 'Emoji', 'fire'],
  ])('narrows the search the way its `!` prefix does: %s', async (text, name, rest) => {
    const bar = await mount();
    await bar.say(text);
    expect(bar.box()).toEqual([name, rest]);
    expect(bar.performed).toEqual([]);
    expect(bar.opened).toEqual([]);
  });

  it.each([
    ['clipboard hello', 'clip', 'hello'],
    ['shell git status', 'shell', 'git status'],
    ['terminal ls', 'shell', 'ls'],
  ])('opens the view its prefix does, with the rest: %s', async (text, id, rest) => {
    const bar = await mount();
    await bar.say(text);
    expect(bar.opened).toEqual([[id, rest]]);
    expect(bar.box()).toEqual([null, '']);
    // Nothing runs in the view without a command word.
    expect(bar.entered).toEqual([]);
  });

  it('leaves `note` to the search, as typing `!note` does', async () => {
    const bar = await mount();
    await bar.say('note shopping list');
    expect(bar.box()).toEqual([null, '!note shopping list']);
  });
});

describe('open, go and enter', () => {
  it.each(['Open Firefox.', 'firefox open', 'firefox go', 'firefox enter'])(
    'run the top row on release: %s',
    async (text) => {
      const bar = await mount();
      const typed = text.includes('Firefox') ? 'Firefox' : 'firefox';
      bar.replies[typed] = app(typed, 'firefox');
      await bar.say(text);
      expect(bar.performed).toEqual([{ do: 'launch', appId: 'firefox', window: 'front' }]);
      expect(bar.voice.hint.value).toBe('Open');
    }
  );

  it('are only recognized at the end, so "go to the store" is plain text', async () => {
    const bar = await mount();
    await bar.say('go to the store');
    expect(bar.box()).toEqual([null, 'go to the store']);
    expect(bar.performed).toEqual([]);
  });

  it('run the top row of a scoped search', async () => {
    const bar = await mount();
    const file = row('file', 'budget.xlsx', { path: 'C:/docs/budget.xlsx', section: 'files' });
    bar.replies['!f budget'] = response({ text: 'budget', items: [file], preselect: 0 });
    await bar.say('file budget open');
    expect(bar.box()).toEqual(['Files', 'budget']);
    expect(bar.performed).toEqual([{ do: 'file', path: 'C:/docs/budget.xlsx' }]);
  });

  it('send the words the way Enter would when no row takes them', async () => {
    const bar = await mount();
    bar.replies['!f budget'] = response({ text: 'budget' });
    await bar.say('file budget open');
    expect(bar.performed).toEqual([{ do: 'run', text: '!f budget', interpret: true }]);
  });

  it.each([
    ['shell git status go', 'shell'],
    ['clipboard hello open', 'clip'],
    ['emoji fire enter', 'emoji'],
  ])('are Enter in the view the words opened: %s', async (text, where) => {
    const bar = await mount();
    await bar.say(text);
    expect(bar.entered).toEqual([where]);
    expect(bar.performed).toEqual([]);
  });
});

describe('search', () => {
  it.each(['search flights to denver', 'flights to denver search', 'google flights to denver'])(
    'runs the web row: %s',
    async (text) => {
      const bar = await mount();
      await bar.say(text);
      expect(bar.performed).toEqual([{ do: 'run', text: 'flights to denver', interpret: true }]);
      expect(bar.voice.hint.value).toBe('Google');
    }
  );

  it('goes to Google itself when the rows have no web row', async () => {
    const bar = await mount();
    bar.replies.firefox = app('firefox', 'firefox');
    await bar.say('firefox search');
    expect(bar.performed).toEqual([{ do: 'open', url: googleUrl('firefox'), clears: 'all' }]);
  });

  it('searches the words without their scope word', async () => {
    const bar = await mount();
    bar.replies['!f budget'] = response({ text: 'budget' });
    await bar.say('files budget search');
    expect(bar.box()).toEqual(['Files', 'budget']);
    expect(bar.performed).toEqual([{ do: 'open', url: googleUrl('budget'), clears: 'all' }]);
  });

  it('searches the words of an emoji search at once: the grid has no rows to wait for', async () => {
    const bar = await mount({ answers: false });
    await bar.say('emoji fire search');
    expect(bar.performed).toEqual([{ do: 'open', url: googleUrl('fire'), clears: 'all' }]);
  });

  it('does nothing in a view the words opened', async () => {
    const bar = await mount();
    await bar.say('shell git status search');
    expect(bar.opened).toEqual([['shell', 'git status']]);
    expect(bar.performed).toEqual([]);
    expect(bar.entered).toEqual([]);
  });
});

describe('ask', () => {
  const aiMode = (text: string) => `${googleUrl(text)}&udm=50`;

  it.each(['ask how do magnets work', 'How do magnets work? Ask.'])(
    "opens Google's AI Mode for the words: %s",
    async (text) => {
      const bar = await mount();
      await bar.say(text);
      const words = text.startsWith('ask') ? 'how do magnets work' : 'How do magnets work';
      expect(bar.performed).toEqual([{ do: 'open', url: aiMode(words), clears: 'all' }]);
      expect(bar.voice.hint.value).toBe('AI Mode');
    }
  );

  it('asks the words themselves when a settings page leads the rows', async () => {
    const bar = await mount();
    const page = row('setting', 'Wi-Fi', { settingId: 'wifi', section: 'settings' });
    bar.replies.wifi = response({ text: 'wifi', target: 'web', preselect: 0, items: [page] });
    await bar.say('ask wifi');
    expect(bar.performed).toEqual([{ do: 'open', url: aiMode('wifi'), clears: 'all' }]);
  });

  it('asks the words themselves when nothing in the rows is a web search', async () => {
    const bar = await mount();
    bar.replies.firefox = app('firefox', 'firefox');
    await bar.say('ask firefox');
    expect(bar.performed).toEqual([{ do: 'open', url: aiMode('firefox'), clears: 'all' }]);
  });
});

describe('cancel', () => {
  it.each(['cancel', 'Never mind!', 'firefox cancel', 'open firefox, never mind.'])(
    'clears the bar and closes it: %s',
    async (text) => {
      const bar = await mount();
      await bar.say(text);
      expect(bar.log.cancelled).toBe(1);
      expect(bar.performed).toEqual([]);
      expect(bar.box()).toEqual([null, '']);
      expect(bar.voice.hint.value).toBe('Cancel');
    }
  );

  it('is not the command when it comes first', async () => {
    const bar = await mount();
    await bar.say('cancel shutdown');
    expect(bar.log.cancelled).toBe(0);
    expect(bar.box()).toEqual([null, 'cancel shutdown']);
  });
});

describe('words an alias takes', () => {
  it('fire the alias and run nothing more', async () => {
    const chrome: Binding = {
      target: 'app:chrome',
      label: 'Chrome',
      hotkey: '',
      alias: 'g',
      direct: true,
    };
    const bar = await mount({ bindings: [chrome] });
    await bar.say('g open');
    expect(bar.fired).toEqual(['app:chrome']);
    expect(bar.performed).toEqual([]);
    expect(bar.box()).toEqual([null, '']);
  });
});

describe('a spoken command and its rows', () => {
  it('waits for the rows of its own words, not the ones already showing', async () => {
    const bar = await mount();
    bar.replies.firefox = app('firefox', 'firefox');
    bar.replies.notes = app('notes', 'notes');
    await bar.say('open firefox');
    await bar.say('open notes');
    expect(bar.performed).toEqual([
      { do: 'launch', appId: 'firefox', window: 'front' },
      { do: 'launch', appId: 'notes', window: 'front' },
    ]);
  });

  it('runs at once on rows the partials already brought in', async () => {
    const bar = await mount();
    bar.replies.firefox = app('firefox', 'firefox');
    await emit('voice-state', { state: 'listening', modelReady: true });
    await emit('voice-partial', { text: 'open firefox' });
    await settled();
    await emit('voice-state', { state: 'finishing', modelReady: true });
    await emit('voice-final', { text: 'open firefox', cancelled: false });
    await settled();
    expect(bar.performed).toEqual([{ do: 'launch', appId: 'firefox', window: 'front' }]);
  });

  it('gives up on rows that never come and sends the words as Enter would', async () => {
    vi.useFakeTimers();
    const bar = await mountWithFakeTimers({ answers: false });
    await emit('voice-state', { state: 'listening', modelReady: true });
    await emit('voice-state', { state: 'finishing', modelReady: true });
    await emit('voice-final', { text: 'open firefox', cancelled: false });
    await vi.advanceTimersByTimeAsync(1400);
    expect(bar.performed).toEqual([]);
    expect(bar.voice.phase.value).toBe('finishing');

    await vi.advanceTimersByTimeAsync(200);
    expect(bar.performed).toEqual([{ do: 'run', text: 'firefox', interpret: true }]);
    expect(bar.voice.phase.value).toBe('idle');
  });

  it('runs nothing for words a new hold has replaced', async () => {
    const bar = await mount({ answers: false });
    await emit('voice-state', { state: 'listening', modelReady: true });
    await emit('voice-state', { state: 'finishing', modelReady: true });
    await emit('voice-final', { text: 'open firefox', cancelled: false });
    await emit('voice-state', { state: 'idle', modelReady: true });
    expect(bar.voice.phase.value).toBe('finishing');

    // The new hold cleared the bar, and the empty bar's rows come in.
    await emit('voice-state', { state: 'listening', modelReady: true });
    bar.entry.shown('');
    await settled();
    expect(bar.performed).toEqual([]);
    expect(bar.voice.phase.value).toBe('listening');
  });
});

/** `mount` while the clock is the test's: the wait for the app's events is advanced by hand. */
async function mountWithFakeTimers(options: Parameters<typeof mount>[0]) {
  const mounting = mount(options);
  await vi.advanceTimersByTimeAsync(1);
  return mounting;
}

describe('keys during a hold', () => {
  function key(name: string, code = '', repeat = false) {
    const event = {
      key: name,
      code,
      repeat,
      preventDefault: vi.fn(),
      stopImmediatePropagation: vi.fn(),
    };
    return event as unknown as KeyboardEvent & typeof event;
  }

  it('pass through when no hold is on', async () => {
    const bar = await mount();
    expect(bar.voice.onKey(key('Escape'))).toBe(false);
    expect(bar.voice.onKey(key(' ', 'Space'))).toBe(false);
  });

  it("are swallowed when they are the held shortcut's, and left alone otherwise", async () => {
    const bar = await mount();
    await emit('voice-state', { state: 'listening', modelReady: true });
    for (const held of [key('Control', 'ControlLeft'), key('Alt', 'AltLeft'), key(' ', 'Space')]) {
      expect(bar.voice.onKey(held)).toBe(true);
      expect(held.preventDefault).toHaveBeenCalled();
    }
    expect(bar.voice.onKey(key('a', 'KeyA'))).toBe(false);
    expect(bar.voice.phase.value).toBe('listening');
  });

  it('end the hold on Esc, and the words that were on their way run nothing', async () => {
    const bar = await mount();
    bar.replies.firefox = app('firefox', 'firefox');
    await emit('voice-state', { state: 'listening', modelReady: true });
    await emit('voice-partial', { text: 'open firefox' });
    expect(bar.voice.onKey(key('Escape'))).toBe(true);
    expect(bar.voice.phase.value).toBe('idle');
    expect(commands).toEqual(['voice_cancel']);

    await emit('voice-state', { state: 'finishing', modelReady: true });
    await emit('voice-final', { text: '', cancelled: true });
    await emit('voice-state', { state: 'idle', modelReady: true });
    await settled();
    expect(bar.performed).toEqual([]);
  });

  it('stop a command that was waiting for its rows on Esc', async () => {
    const bar = await mount({ answers: false });
    await emit('voice-state', { state: 'listening', modelReady: true });
    await emit('voice-state', { state: 'finishing', modelReady: true });
    await emit('voice-final', { text: 'open firefox', cancelled: false });
    expect(bar.voice.onKey(key('Escape'))).toBe(true);
    bar.entry.shown('firefox');
    await settled();
    expect(bar.performed).toEqual([]);
    expect(bar.voice.phase.value).toBe('idle');
  });
});

describe('a hold that fails', () => {
  it('says why in the bar', async () => {
    const bar = await mount();
    await emit('voice-state', { state: 'listening', modelReady: true });
    await emit('voice-error', { message: 'No microphone' });
    await emit('voice-final', { text: '', cancelled: true });
    await emit('voice-state', { state: 'idle', modelReady: true });
    expect(bar.notice.value).toBe('No microphone');
    expect(bar.voice.phase.value).toBe('idle');
  });
});

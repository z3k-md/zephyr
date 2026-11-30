import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { watch } from 'vue';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { saveFocus, saveMode, saveSettings, saveTheme, saveVolumeKeys } from '../api';
import type { FocusSettings, Snapshot } from '../types';

// Tauri's mocks stand in for the app. They hang on a window, which Node doesn't have, and a
// failed command is logged with the page's address.
beforeEach(() => {
  vi.stubGlobal('window', { crypto: globalThis.crypto });
  vi.stubGlobal('location', { pathname: '/', search: '' });
});
afterEach(() => {
  clearMocks();
  vi.unstubAllGlobals();
});

const FOCUS: FocusSettings = { seconds: 1500, breakSeconds: 300, apps: [], sites: [] };
const START = {
  theme: 'violet',
  mode: 'dark',
  volumeKeys: false,
  summonShortcut: 'alt+space',
  launchAtStartup: false,
  focus: FOCUS,
} as Snapshot;

type Args = Record<string, unknown>;

/** What a command does to the app's settings. A refusal is thrown as its message, as Rust's is. */
function changed(settings: Snapshot, command: string, args: Args): Snapshot {
  switch (command) {
    case 'save_theme':
      if (args.theme === 'plaid') throw 'No theme called plaid';
      return { ...settings, theme: args.theme as string };
    case 'save_mode':
      return { ...settings, mode: args.mode as string };
    case 'save_volume_keys':
      return { ...settings, volumeKeys: args.on as boolean };
    case 'save_settings':
      return {
        ...settings,
        summonShortcut: args.summonShortcut as string,
        launchAtStartup: args.launchAtStartup as boolean,
      };
    case 'save_focus': {
      const focus = args.focus as FocusSettings;
      if (focus.seconds < 60) throw 'A session lasts at least a minute';
      return { ...settings, focus };
    }
    default:
      throw `No command called ${command}`;
  }
}

/**
 * A settings window on a stand-in app. The app saves what each command asks and answers with
 * the new settings, at once or, while it is held, when the test says. Its events are the
 * test's to send, so each test picks which of a save's reply and event arrives first. Every
 * reply and event is a copy, as it is when it comes from Rust.
 */
async function settingsWindow() {
  let settings = START;
  const asked: [string, Args][] = [];
  let holding = false;
  const held: { command: string; answer: () => void }[] = [];
  mockIPC(
    async (command, args) => {
      if (command === 'get_snapshot') return structuredClone(settings);
      if (command === 'log_webview') return undefined;
      asked.push([command, args as Args]);
      let refusal: unknown = null;
      try {
        settings = changed(settings, command, args as Args);
      } catch (thrown) {
        refusal = thrown;
      }
      const reply = settings;
      if (holding) await new Promise<void>((answer) => held.push({ command, answer }));
      if (refusal !== null) throw refusal;
      return structuredClone(reply);
    },
    { shouldMockEvents: true }
  );

  // Each test gets a window of its own: the settings and the saves are kept once per page.
  vi.resetModules();
  const { loadSnapshot, snapshot } = await import('../snapshot');
  const { saved, saves } = await import('./saves');
  await loadSnapshot();

  return {
    snapshot,
    saved,
    saves,
    app: {
      /** Every save the app has been asked for, in the order they reached it. */
      asked,
      settings: () => settings,
      /** From now on a command is answered only when `answer` says. */
      hold: () => void (holding = true),
      /** Answers the command held longest, or the one of that name, once it has arrived. */
      async answer(command?: string) {
        await settled();
        const at = command ? held.findIndex((waiting) => waiting.command === command) : 0;
        held.splice(at, 1)[0].answer();
        await settled();
      },
      /** Sends the window these settings as the event that follows a change. */
      tell: (told: Snapshot = settings) => emit('state-changed', structuredClone(told)),
      /** Another window saves a change. Its event is the test's to send too, with `tell`. */
      elsewhere(change: Partial<Snapshot>): Snapshot {
        settings = { ...settings, ...change };
        return settings;
      },
    },
  };
}

const settled = () => new Promise((resolve) => setTimeout(resolve));

test('saves go out one at a time, in the order they were made, whichever page made them', async () => {
  const { app, saves, snapshot } = await settingsWindow();
  const theme = saves();
  const sound = saves();
  app.hold();

  const first = theme.save(() => saveTheme('ocean'));
  const second = sound.save(() => saveVolumeKeys(true));
  const third = theme.save(() => saveMode('light'));
  await settled();
  expect(app.asked).toEqual([['save_theme', { theme: 'ocean' }]]);

  await app.answer();
  expect(app.asked.map(([command]) => command)).toEqual(['save_theme', 'save_volume_keys']);

  await app.answer();
  await app.answer();
  expect(await Promise.all([first, second, third])).toEqual([true, true, true]);
  expect(app.asked.map(([command]) => command)).toEqual([
    'save_theme',
    'save_volume_keys',
    'save_mode',
  ]);
  expect(snapshot.value).toMatchObject({ theme: 'ocean', volumeKeys: true, mode: 'light' });
});

test('a save made before the last one is answered is built on it', async () => {
  const { app, saves, snapshot } = await settingsWindow();
  const sound = saves();
  const shortcut = saves();
  const startup = saves();
  app.hold();

  // The same switch flipped twice ends where it started.
  void sound.save((settings) => saveVolumeKeys(!settings.volumeKeys));
  void sound.save((settings) => saveVolumeKeys(!settings.volumeKeys));
  // Two controls on one command: each sends the other's setting along with its own.
  void shortcut.save((settings) => saveSettings('ctrl+space', settings.launchAtStartup));
  const last = startup.save((settings) => saveSettings(settings.summonShortcut, true));
  for (let answers = 0; answers < 4; answers += 1) await app.answer();
  await last;

  expect(app.asked).toEqual([
    ['save_volume_keys', { on: true }],
    ['save_volume_keys', { on: false }],
    ['save_settings', { summonShortcut: 'ctrl+space', launchAtStartup: false }],
    ['save_settings', { summonShortcut: 'ctrl+space', launchAtStartup: true }],
  ]);
  expect(snapshot.value).toMatchObject({
    volumeKeys: false,
    summonShortcut: 'ctrl+space',
    launchAtStartup: true,
  });
});

test('a draft edited again before it is saved carries the first edit, and shows the last one sent', async () => {
  const { app, saves } = await settingsWindow();
  const focus = saves().draft((settings) => settings?.focus ?? FOCUS, saveFocus);
  expect(focus.value.value).toEqual(FOCUS);
  app.hold();

  void focus.save({ ...focus.value.value, seconds: 3000 });
  const second = focus.save({ ...focus.value.value, sites: ['x.com'] });
  expect(focus.value.value).toEqual({ ...FOCUS, seconds: 3000, sites: ['x.com'] });

  await app.answer();
  // The first is saved, and the draft still shows the second.
  expect(focus.value.value).toEqual({ ...FOCUS, seconds: 3000, sites: ['x.com'] });
  await app.answer();
  expect(await second).toBe(true);

  expect(app.asked).toEqual([
    ['save_focus', { focus: { ...FOCUS, seconds: 3000 } }],
    ['save_focus', { focus: { ...FOCUS, seconds: 3000, sites: ['x.com'] } }],
  ]);
  expect(focus.value.value).toEqual({ ...FOCUS, seconds: 3000, sites: ['x.com'] });
});

test('a refused save says why and leaves the settings as they were', async () => {
  const { saved, saves, snapshot } = await settingsWindow();
  const page = saves();
  const before = snapshot.value;

  expect(await page.save(() => saveTheme('plaid'))).toBe(false);
  expect(page.error.value).toBe('No theme called plaid');
  expect(snapshot.value).toBe(before);
  expect(saved.value).toBe(0);

  // The next one that goes through clears it.
  expect(await page.save(() => saveTheme('ocean'))).toBe(true);
  expect(page.error.value).toBeNull();
  expect(snapshot.value?.theme).toBe('ocean');
  expect(saved.value).toBe(1);
});

test('a refused draft goes back to the saved one, and an edit made meanwhile still carries it', async () => {
  const { app, saves } = await settingsWindow();
  const page = saves();
  const focus = page.draft((settings) => settings?.focus ?? FOCUS, saveFocus);

  expect(await focus.save({ ...FOCUS, seconds: 0 })).toBe(false);
  expect(page.error.value).toBe('A session lasts at least a minute');
  expect(focus.value.value).toEqual(FOCUS);

  // An edit made while the refused one was still out was built on it, so it is refused too.
  void focus.save({ ...focus.value.value, seconds: 0 });
  const second = focus.save({ ...focus.value.value, sites: ['x.com'] });
  expect(await second).toBe(false);
  expect(app.asked[app.asked.length - 1]).toEqual([
    'save_focus',
    { focus: { ...FOCUS, seconds: 0, sites: ['x.com'] } },
  ]);
  expect(focus.value.value).toEqual(FOCUS);
});

test('a reply that arrives after a newer change does not undo it', async () => {
  const { app, saves, snapshot } = await settingsWindow();
  const page = saves();
  app.hold();

  const saving = page.save(() => saveTheme('ocean'));
  await settled();
  // The save's own event gets here first, then another window's change, then the reply.
  await app.tell();
  app.elsewhere({ mode: 'light' });
  await app.tell();
  await app.answer();

  expect(await saving).toBe(true);
  expect(snapshot.value).toMatchObject({ theme: 'ocean', mode: 'light' });
});

test('a reply is still taken when only an older change arrived while its save was out', async () => {
  const { app, saves, snapshot } = await settingsWindow();
  const page = saves();
  // Another window's change is saved, and its event is still on its way here.
  const older = app.elsewhere({ mode: 'light' });
  app.hold();

  const saving = page.save(() => saveTheme('ocean'));
  await settled();
  await app.tell(older);
  expect(snapshot.value).toMatchObject({ theme: 'violet', mode: 'light' });
  await app.answer();

  expect(await saving).toBe(true);
  expect(snapshot.value).toMatchObject({ theme: 'ocean', mode: 'light' });
});

test("a save's reply and its event change the settings once, whichever arrives first", async () => {
  const { app, saves, snapshot } = await settingsWindow();
  const page = saves();
  let changes = 0;
  watch(snapshot, () => (changes += 1), { flush: 'sync' });

  // The reply, then the event.
  expect(await page.save(() => saveTheme('ocean'))).toBe(true);
  await app.tell();
  expect(changes).toBe(1);

  // The event, then the reply.
  app.hold();
  const second = page.save(() => saveMode('light'));
  await settled();
  await app.tell();
  await app.answer();
  expect(await second).toBe(true);
  expect(changes).toBe(2);
  expect(snapshot.value).toMatchObject({ theme: 'ocean', mode: 'light' });

  // An event with something new still lands after a reply was taken.
  const third = page.save(() => saveTheme('violet'));
  await app.answer();
  expect(await third).toBe(true);
  app.elsewhere({ volumeKeys: true });
  await app.tell();
  expect(changes).toBe(4);
  expect(snapshot.value).toMatchObject({ theme: 'violet', volumeKeys: true });
});

test('a reply that arrives before its event is taken, and that event does not cost the next reply', async () => {
  const { app, saves, snapshot } = await settingsWindow();
  const page = saves();

  expect(await page.save(() => saveTheme('ocean'))).toBe(true);
  expect(snapshot.value?.theme).toBe('ocean');
  const first = app.settings();

  // The first save's event arrives while the second is out.
  app.hold();
  const second = page.save(() => saveMode('light'));
  await settled();
  await app.tell(first);
  await app.answer();
  expect(await second).toBe(true);
  expect(snapshot.value).toMatchObject({ theme: 'ocean', mode: 'light' });

  await app.tell();
  expect(snapshot.value).toMatchObject({ theme: 'ocean', mode: 'light' });
});

test("busy is true exactly while one of the page's saves is out or waiting its turn", async () => {
  const { app, saves } = await settingsWindow();
  const theme = saves();
  const sound = saves();
  expect(theme.busy.value).toBe(false);
  app.hold();

  const first = sound.save(() => saveVolumeKeys(true));
  const second = theme.save(() => saveTheme('ocean'));
  const third = theme.save(() => saveMode('light'));
  // The theme page's saves are waiting behind the sound page's.
  expect([sound.busy.value, theme.busy.value]).toEqual([true, true]);

  await app.answer();
  await first;
  expect([sound.busy.value, theme.busy.value]).toEqual([false, true]);

  await app.answer();
  await second;
  expect(theme.busy.value).toBe(true);

  await app.answer();
  await third;
  expect(theme.busy.value).toBe(false);

  // A refused save lets go too.
  const refused = theme.save(() => saveTheme('plaid'));
  expect(theme.busy.value).toBe(true);
  await app.answer();
  expect(await refused).toBe(false);
  expect(theme.busy.value).toBe(false);
});

test("a place apart does not wait for the window's saves, nor they for it", async () => {
  const { app, saves, snapshot } = await settingsWindow();
  const page = saves();
  const slow = saves({ apart: true });
  app.hold();

  const waiting = slow.save(() => saveVolumeKeys(true));
  const first = page.save(() => saveTheme('ocean'));
  const second = page.save(() => saveMode('light'));
  await settled();
  // Each line has a save out at once.
  expect(app.asked.map(([command]) => command)).toEqual(['save_volume_keys', 'save_theme']);

  // The page's saves are answered while the slow one is still out.
  await app.answer('save_theme');
  expect(await first).toBe(true);
  await app.answer('save_mode');
  expect(await second).toBe(true);
  expect([slow.busy.value, page.busy.value]).toEqual([true, false]);

  await app.answer();
  expect(await waiting).toBe(true);
  // The slow save's reply is older than the page's. The events put the settings right.
  await app.tell();
  expect(snapshot.value).toMatchObject({ volumeKeys: true, theme: 'ocean', mode: 'light' });
});

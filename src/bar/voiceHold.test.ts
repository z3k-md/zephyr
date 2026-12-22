import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { effectScope, type EffectScope } from 'vue';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { useHold, type HoldFinal, type HoldOptions } from './voiceHold';

// Tauri's mocks stand in for the app: the tests send the events Rust would, in the order it
// sends them, and read the hold the way the bar does. The pill is tested through usePill.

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
  clearMocks();
  vi.unstubAllGlobals();
});

const settled = () => new Promise((resolve) => setTimeout(resolve));

/** The hold as a mounted view would have it, once the app is sending its events. */
async function mount(family: 'bar' | 'pill', options: HoldOptions = {}) {
  const view = effectScope();
  views.push(view);
  const hold = view.run(() => useHold(family, options))!;
  await settled();
  return hold;
}

type Phase = 'listening' | 'finishing' | 'idle';

/** What Rust sends the bar. */
const voice = {
  state: (state: Phase, modelReady = true) => emit('voice-state', { state, modelReady }),
  level: (level: number) => emit('voice-level', { level }),
  partial: (text: string) => emit('voice-partial', { text }),
  final: (text: string, cancelled = false) => emit('voice-final', { text, cancelled }),
  error: (message: string) => emit('voice-error', { message }),
};

/** A bar that takes its time over the final words: the test says when it's done. */
function slowBar() {
  const finals: HoldFinal[] = [];
  const finish: (() => void)[] = [];
  const options: HoldOptions = {
    final(final) {
      finals.push(final);
      return new Promise<void>((resolve) => finish.push(resolve));
    },
  };
  return { finals, finish, options };
}

describe('a hold in the bar', () => {
  it('listens, hears the words change, finishes, and hands the last words over once', async () => {
    const began = vi.fn();
    const heard = vi.fn();
    const final = vi.fn();
    const hold = await mount('bar', { began, heard, final });
    expect(hold.phase.value).toBe('idle');

    await voice.state('listening');
    expect(hold.phase.value).toBe('listening');
    expect(hold.modelReady.value).toBe(true);
    expect(began).toHaveBeenCalledTimes(1);

    await voice.level(0.4);
    expect(hold.level.value).toBe(0.4);
    await voice.level(7);
    expect(hold.level.value).toBe(1);
    await voice.level(Number.NaN);
    expect(hold.level.value).toBe(0);

    await voice.partial('open');
    await voice.partial('open fire');
    expect(hold.words.value).toBe('open fire');
    expect(heard.mock.calls).toEqual([['open'], ['open fire']]);

    await voice.level(0.6);
    await voice.state('finishing');
    expect(hold.phase.value).toBe('finishing');
    expect(hold.level.value).toBe(0);

    await voice.final('Open Firefox.');
    expect(final).toHaveBeenCalledTimes(1);
    expect(final.mock.calls[0][0]).toMatchObject({ text: 'Open Firefox.' });
    expect(hold.phase.value).toBe('idle');

    await voice.state('idle');
    expect(hold.phase.value).toBe('idle');
    expect(began).toHaveBeenCalledTimes(1);
    expect(commands).toEqual([]);
  });

  it('draws no level and takes no words outside a hold', async () => {
    const heard = vi.fn();
    const hold = await mount('bar', { heard });
    await voice.level(0.8);
    await voice.partial('stray words');
    expect(hold.level.value).toBe(0);
    expect(hold.words.value).toBe('');
    expect(heard).not.toHaveBeenCalled();

    await voice.state('listening');
    await voice.state('finishing');
    await voice.level(0.8);
    expect(hold.level.value).toBe(0);
  });

  it('stays finishing while the words are acted on, deaf to late partials and to idle', async () => {
    const { finals, finish, options } = slowBar();
    const heard = vi.fn();
    const hold = await mount('bar', { ...options, heard });
    await voice.state('listening');
    await voice.partial('firefox');
    await voice.state('finishing');
    await voice.final('firefox open');
    expect(finals).toHaveLength(1);

    await voice.state('idle');
    await voice.partial('firefox opened late');
    expect(hold.phase.value).toBe('finishing');
    expect(hold.words.value).toBe('firefox');
    expect(heard).toHaveBeenCalledTimes(1);
    expect(finals[0].stale()).toBe(false);

    finish[0]();
    await settled();
    expect(hold.phase.value).toBe('idle');
  });

  it('has no words to act on when the hold was cancelled or heard nothing', async () => {
    const final = vi.fn();
    const hold = await mount('bar', { final });
    for (const [text, cancelled] of [
      ['', false],
      ['   ', false],
      ['open firefox', true],
    ] as const) {
      await voice.state('listening');
      await voice.state('finishing');
      await voice.final(text, cancelled);
      expect(hold.phase.value).toBe('idle');
      await voice.state('idle');
    }
    expect(final).not.toHaveBeenCalled();
  });

  it('makes the final words of an earlier hold stale once a new one begins', async () => {
    const { finals, finish, options } = slowBar();
    const hold = await mount('bar', options);
    await voice.state('listening');
    await voice.state('finishing');
    await voice.final('search flights');
    await voice.state('idle');
    expect(finals[0].stale()).toBe(false);

    await voice.state('listening');
    expect(finals[0].stale()).toBe(true);
    expect(hold.phase.value).toBe('listening');

    // The earlier words finishing late doesn't end the hold that's listening now.
    finish[0]();
    await settled();
    expect(hold.phase.value).toBe('listening');

    await voice.partial('open notes');
    expect(hold.words.value).toBe('open notes');
    await voice.state('finishing');
    await voice.final('open notes');
    expect(finals).toHaveLength(2);
    expect(finals[1].stale()).toBe(false);
    finish[1]();
    await settled();
    expect(hold.phase.value).toBe('idle');
  });

  it('ends at once on Esc, tells the app to stop, and drops the final on its way', async () => {
    const final = vi.fn();
    const hold = await mount('bar', { final });
    await voice.state('listening');
    await voice.partial('open fire');
    hold.cancel();
    expect(hold.phase.value).toBe('idle');
    expect(commands).toEqual(['voice_cancel']);

    // Rust winds the cancelled hold down.
    await voice.state('finishing');
    expect(hold.phase.value).toBe('idle');
    await voice.final('', true);
    await voice.state('idle');
    expect(hold.phase.value).toBe('idle');
    expect(final).not.toHaveBeenCalled();
  });

  it('drops words that were already on their way when Esc came after letting go', async () => {
    const final = vi.fn();
    const hold = await mount('bar', { final });
    await voice.state('listening');
    await voice.state('finishing');
    hold.cancel();
    // The mic is already closed, so there is nothing to stop.
    expect(commands).toEqual([]);
    await voice.final('open firefox');
    await voice.state('idle');
    expect(final).not.toHaveBeenCalled();
    expect(hold.phase.value).toBe('idle');

    // The next hold's words are wanted again.
    await voice.state('listening');
    await voice.state('finishing');
    await voice.final('open firefox');
    expect(final).toHaveBeenCalledTimes(1);
  });

  it('makes the words stale when Esc comes while they are being acted on', async () => {
    const { finals, finish, options } = slowBar();
    const hold = await mount('bar', options);
    await voice.state('listening');
    await voice.state('finishing');
    await voice.final('ask how do magnets work');
    expect(hold.phase.value).toBe('finishing');

    hold.cancel();
    expect(finals[0].stale()).toBe(true);
    expect(hold.phase.value).toBe('idle');
    finish[0]();
    await settled();
    expect(hold.phase.value).toBe('idle');
  });

  it('does nothing on Esc with no hold', async () => {
    const final = vi.fn();
    const hold = await mount('bar', { final });
    hold.cancel();
    expect(commands).toEqual([]);
    await voice.state('listening');
    await voice.state('finishing');
    await voice.final('open firefox');
    expect(final).toHaveBeenCalledTimes(1);
  });

  // The pill keeps listening through this; the bar doesn't.
  it('takes the mic down when the model becomes ready mid-hold, until the final words', async () => {
    const { finals, finish, options } = slowBar();
    const began = vi.fn();
    const heard = vi.fn();
    const hold = await mount('bar', { ...options, began, heard });
    await voice.state('listening', false);
    expect(hold.phase.value).toBe('listening');
    expect(hold.modelReady.value).toBe(false);

    await voice.state('listening', true);
    expect(hold.modelReady.value).toBe(true);
    expect(began).toHaveBeenCalledTimes(1);
    expect(hold.phase.value).toBe('idle');

    await voice.level(0.5);
    await voice.partial('open fire');
    await voice.state('finishing');
    expect(hold.phase.value).toBe('idle');
    expect(hold.level.value).toBe(0);
    expect(heard).not.toHaveBeenCalled();

    // The words still arrive, and show as finishing while they're acted on.
    await voice.final('open firefox');
    expect(finals).toHaveLength(1);
    expect(hold.phase.value).toBe('finishing');
    finish[0]();
    await settled();
    expect(hold.phase.value).toBe('idle');
  });

  it('says why a hold failed, until the next one', async () => {
    const final = vi.fn();
    const hold = await mount('bar', { final });
    await voice.state('listening');
    await voice.error('No microphone');
    await voice.final('', true);
    await voice.state('idle');
    expect(hold.outcome.value).toEqual({ outcome: 'error', message: 'No microphone' });
    expect(hold.phase.value).toBe('idle');
    expect(final).not.toHaveBeenCalled();

    await voice.state('listening');
    expect(hold.outcome.value).toBeNull();
  });

  it('stops following the app once its view unmounts', async () => {
    const hold = await mount('bar');
    views.pop()!.stop();
    // The stand-in app warns that nobody is listening any more.
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    await voice.state('listening');
    expect(hold.phase.value).toBe('idle');
    vi.restoreAllMocks();
  });
});

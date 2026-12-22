import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { effectScope, type EffectScope } from 'vue';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import type { DictateOutcome } from '../types';
import { smoothLevel, usePill, type Pill } from './dictate';

// Tauri's mocks stand in for the app: the tests send the events Rust would, and read what
// the pill would draw after each.

let views: EffectScope[] = [];
beforeEach(() => {
  vi.stubGlobal('window', { crypto: globalThis.crypto });
  mockIPC(() => undefined, { shouldMockEvents: true });
});
afterEach(() => {
  for (const view of views) view.stop();
  views = [];
  clearMocks();
  vi.unstubAllGlobals();
});

/** The pill as its mounted view would have it, once the app is sending its events. */
async function mount(mac = false): Promise<Pill> {
  const view = effectScope();
  views.push(view);
  const pill = view.run(() => usePill(mac))!;
  await new Promise((resolve) => setTimeout(resolve));
  return pill;
}

type Phase = 'listening' | 'finishing' | 'idle';

const state = (phase: Phase, extra: { latched?: boolean; modelReady?: boolean } = {}) =>
  emit('dictate-state', { state: phase, latched: false, modelReady: true, ...extra });
const level = (heard: number) => emit('dictate-level', { level: heard });
const partial = (text: string) => emit('dictate-partial', { text });
const done = (outcome: DictateOutcome, message: string | null = null) =>
  emit('dictate-done', { outcome, message });
const hidden = () => emit('dictate-hidden');

/** The pill's words at this moment. */
function drawn(pill: Pill) {
  return {
    outcome: pill.outcome.value,
    live: pill.live.value,
    standing: pill.standing.value,
    transcript: pill.transcript.value,
    hint: pill.hint.value,
  };
}

describe('the dictation pill', () => {
  it('draws nothing before a dictation', async () => {
    const pill = await mount();
    expect(pill.live.value).toBe(false);
    expect(pill.outcome.value).toBeNull();
  });

  it('follows a held dictation from listening to inserted', async () => {
    const pill = await mount();
    await state('listening', { modelReady: false });
    expect(drawn(pill)).toEqual({
      outcome: null,
      live: true,
      standing: { text: 'Listening…', note: 'Loading speech model…' },
      transcript: '',
      hint: 'Release to insert',
    });

    // The speech model is ready: the same hold, without the loading line.
    await state('listening');
    expect(pill.standing.value).toEqual({ text: 'Listening…', note: null });

    await partial('Dear team');
    expect(drawn(pill)).toMatchObject({ standing: null, transcript: 'Dear team' });

    await state('finishing');
    expect(drawn(pill)).toMatchObject({ transcript: 'Dear team', hint: 'Inserting…', live: true });

    await done('pasted');
    await state('idle');
    expect(drawn(pill)).toMatchObject({ outcome: 'Inserted', live: false, hint: '' });

    await hidden();
    expect(drawn(pill)).toMatchObject({ outcome: null, live: false, transcript: '' });
  });

  it('tells a tapped dictation how to finish, with the keys only Windows has', async () => {
    const windows = await mount(false);
    const mac = await mount(true);
    await state('listening');
    expect(windows.hint.value).toBe('Release to insert');
    expect(mac.hint.value).toBe('Release to insert');

    await state('listening', { latched: true });
    expect(windows.hint.value).toBe('Enter to insert · Esc to cancel');
    expect(mac.hint.value).toBe('Press the shortcut again to insert');

    await state('finishing', { latched: true });
    expect(windows.hint.value).toBe('Inserting…');
    expect(mac.hint.value).toBe('Inserting…');
  });

  it('keeps the whole transcript, with every kind of line ending as one break', async () => {
    const pill = await mount();
    await state('listening');
    await partial('one\ntwo\nthree\n');
    expect(pill.transcript.value).toBe('one\ntwo\nthree\n');
    await partial('a\r\nb\rc');
    expect(pill.transcript.value).toBe('a\nb\nc');
  });

  it('goes back to "Listening…" when the words so far are blank', async () => {
    const pill = await mount();
    await state('listening');
    await partial('hello');
    await partial('   \n  ');
    expect(pill.transcript.value).toBe('');
    expect(pill.standing.value).toEqual({ text: 'Listening…', note: null });
  });

  it.each([
    ['copied', null, 'Copied: the window changed'],
    ['needsPermission', null, 'Copied. Allow pasting in Settings'],
    ['pasted', 'extra', 'Inserted'],
    ['error', ' No microphone ', 'No microphone'],
  ] as const)('names the result it keeps on screen: %s', async (outcome, message, line) => {
    const pill = await mount();
    await state('listening');
    await state('finishing');
    await done(outcome, message);
    await state('idle');
    expect(pill.outcome.value).toBe(line);
    expect(pill.live.value).toBe(false);
  });

  it.each([
    ['empty', null],
    ['cancelled', 'ignored'],
    ['error', null],
    ['error', '  '],
  ] as const)('says nothing new after %s (%s)', async (outcome, message) => {
    const pill = await mount();
    await state('listening');
    await partial('hello');
    await state('finishing');
    await done(outcome, message);
    await state('idle');
    // What was on screen stays until the window hides.
    expect(drawn(pill)).toEqual({
      outcome: null,
      live: true,
      standing: null,
      transcript: 'hello',
      hint: '',
    });
  });

  it('keeps its words when a tap latches it', async () => {
    const pill = await mount();
    await state('listening');
    await partial('dear');
    await state('listening', { latched: true });
    expect(drawn(pill)).toMatchObject({
      transcript: 'dear',
      hint: 'Enter to insert · Esc to cancel',
    });
  });

  it('shows a tap let go before listening began as inserting', async () => {
    const pill = await mount();
    await state('finishing');
    expect(drawn(pill)).toMatchObject({ live: true, hint: 'Inserting…' });
  });

  it('ignores words that arrive after the dictation ended', async () => {
    const pill = await mount();
    await state('listening');
    await partial('hello');
    await state('finishing');
    await done('empty');
    await state('idle');
    await partial('late words');
    expect(pill.transcript.value).toBe('hello');
  });

  it('starts the next dictation clean, even before the window hid', async () => {
    const pill = await mount();
    await state('listening');
    await partial('first');
    await state('finishing');
    await done('pasted');
    await state('idle');

    await state('listening');
    expect(drawn(pill)).toEqual({
      outcome: null,
      live: true,
      standing: { text: 'Listening…', note: null },
      transcript: '',
      hint: 'Release to insert',
    });
  });

  it('leaves the last result standing after an empty or cancelled one', async () => {
    const pill = await mount();
    await state('listening');
    await done('copied');
    for (const [outcome, message] of [
      ['empty', null],
      ['cancelled', 'ignored'],
      ['error', '  '],
      ['error', null],
    ] as const) {
      await done(outcome, message);
    }
    expect(pill.outcome.value).toBe('Copied: the window changed');

    await done('error', 'No microphone');
    expect(pill.outcome.value).toBe('No microphone');
  });

  it('keeps its words when the speech model becomes ready mid-dictation', async () => {
    const pill = await mount();
    await state('listening', { modelReady: false });
    await partial('dear');
    await state('listening');
    expect(drawn(pill)).toMatchObject({ live: true, standing: null, transcript: 'dear' });
    await partial('dear team');
    expect(pill.transcript.value).toBe('dear team');
  });

  it('is cleared while its window is hidden, and starts the next one clean', async () => {
    const pill = await mount();
    await state('listening', { latched: true });
    await level(0.9);
    await partial('dear team');
    await state('finishing');
    await done('pasted');
    await state('idle');
    await hidden();
    expect(drawn(pill)).toMatchObject({ outcome: null, live: false, transcript: '' });

    await state('listening');
    expect(pill.level.value).toBe(0);
    expect(drawn(pill)).toMatchObject({ live: true, transcript: '', hint: 'Release to insert' });
  });

  it('draws the mic level smoothed, and flat unless listening', async () => {
    const pill = await mount();
    await level(1);
    expect(pill.level.value).toBe(0);
    await state('listening');
    await level(1);
    expect(pill.level.value).toBeCloseTo(0.55);
    await level(0);
    expect(pill.level.value).toBeCloseTo(0.55 * 0.72);
    await state('finishing');
    expect(pill.level.value).toBe(0);
  });
});

describe('smoothLevel', () => {
  it('rises faster than it falls and stays inside 0..1', () => {
    const up = smoothLevel(0, 1);
    const downStep = 1 - smoothLevel(1, 0);
    expect(up).toBeCloseTo(0.55);
    expect(downStep).toBeCloseTo(0.28);
    expect(up).toBeGreaterThan(downStep);
    expect(smoothLevel(0, 5)).toBeLessThanOrEqual(1);
    expect(smoothLevel(1, -3)).toBeGreaterThanOrEqual(0);
  });

  it('treats a bad sample as silence', () => {
    expect(smoothLevel(0, Number.NaN)).toBe(0);
    expect(smoothLevel(0.5, Number.POSITIVE_INFINITY)).toBeCloseTo(0.5 * 0.72);
  });
});

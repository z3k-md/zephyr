import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { STEP, useMixer, type MixerLevel } from './mixer';

// Tauri's mocks stand in for the app: each test reads what the system was asked to set.

let sent: [string, unknown][] = [];
let refuse: string | null = null;
beforeEach(() => {
  sent = [];
  refuse = null;
  vi.stubGlobal('window', { crypto: globalThis.crypto });
  vi.stubGlobal('location', { pathname: '/', search: '' });
  mockIPC((command, args) => {
    if (refuse) throw refuse;
    const { key: _key, ...value } = args as Record<string, unknown>;
    sent.push([command, Object.values(value)[0]]);
  });
});
afterEach(() => {
  vi.useRealTimers();
  clearMocks();
  vi.unstubAllGlobals();
});

const settled = () => new Promise((resolve) => setTimeout(resolve));

const speakers: MixerLevel = { key: 'out', name: 'Speakers', icon: '', volume: 0.5, muted: false };
const muted: MixerLevel = { ...speakers, muted: true };

/** A slider 100px wide from x=0, or a fader 100px tall from y=0, for a pointer to press,
 *  move along and let go of. */
function track() {
  const listeners: Record<string, (event: PointerEvent) => void> = {};
  const element = {
    getBoundingClientRect: () => ({ left: 0, width: 100, bottom: 100, height: 100 }),
    setPointerCapture: vi.fn(),
    addEventListener: (type: string, listener: (event: PointerEvent) => void) =>
      (listeners[type] = listener),
    removeEventListener: (type: string) => delete listeners[type],
  };
  const press = (x: number, y = 0) =>
    ({ currentTarget: element, pointerId: 1, clientX: x, clientY: y }) as unknown as PointerEvent;
  return {
    press,
    move: (x: number, y = 0) => listeners.pointermove?.(press(x, y)),
    up: () => listeners.pointerup?.(press(0)),
    listening: () => Object.keys(listeners),
  };
}

describe('the mixer', () => {
  it('turning a muted row up sends the level and unmutes it', async () => {
    const mixer = useMixer(() => undefined);
    mixer.nudge(muted, STEP);
    await settled();
    expect(sent).toEqual([
      ['sound_set_volume', 0.52],
      ['sound_set_muted', false],
    ]);
  });

  it('turning a muted row down sends only the level', async () => {
    const mixer = useMixer(() => undefined);
    mixer.nudge(muted, -STEP);
    await settled();
    expect(sent).toEqual([['sound_set_volume', 0.48]]);
  });

  it('keeps a level it sets inside 0..1, to the hundredth', async () => {
    const mixer = useMixer(() => undefined);
    void mixer.apply(speakers, 1.234, false);
    void mixer.apply({ ...speakers, key: 'in' }, 0.4567, false);
    await settled();
    expect(sent).toEqual([
      ['sound_set_volume', 1],
      ['sound_set_volume', 0.46],
    ]);
  });

  it('clicking mute toggles it, leaving the level alone', async () => {
    const mixer = useMixer(() => undefined);
    mixer.toggleMute(speakers);
    mixer.toggleMute(muted);
    await settled();
    expect(sent).toEqual([
      ['sound_set_muted', true],
      ['sound_set_muted', false],
    ]);
  });

  it('shows a level set here over the system’s until the hold runs out', async () => {
    vi.useFakeTimers({ toFake: ['performance'] });
    const mixer = useMixer(() => undefined, 100);
    void mixer.apply(speakers, 0.9, true);
    expect(mixer.withHeld([speakers])).toEqual([{ ...speakers, volume: 0.9, muted: true }]);
    vi.advanceTimersByTime(99);
    expect(mixer.withHeld([speakers])[0].volume).toBe(0.9);
    vi.advanceTimersByTime(1);
    expect(mixer.withHeld([speakers])).toEqual([speakers]);
  });

  it('says why when the system refuses a level', async () => {
    const onError = vi.fn();
    const mixer = useMixer(onError);
    refuse = 'Device is gone';
    void mixer.apply(speakers, 0.7, false);
    await settled();
    expect(onError).toHaveBeenCalledWith('Device is gone');
  });

  it('dragging a muted row sets the level under the pointer and unmutes it', async () => {
    const mixer = useMixer(() => undefined);
    const slider = track();
    const done = vi.fn();
    mixer.slide(muted, slider.press(25), done);
    await settled();
    slider.move(80);
    slider.move(80);
    await settled();
    expect(sent).toEqual([
      ['sound_set_volume', 0.25],
      ['sound_set_muted', false],
      ['sound_set_volume', 0.8],
    ]);

    slider.up();
    expect(done).toHaveBeenCalledOnce();
    expect(slider.listening()).toEqual([]);
  });

  it('reads a fader from the bottom up', async () => {
    const mixer = useMixer(() => undefined);
    const fader = track();
    mixer.slide(speakers, fader.press(0, 70), undefined, true);
    await settled();
    expect(sent).toEqual([['sound_set_volume', 0.3]]);
  });
});

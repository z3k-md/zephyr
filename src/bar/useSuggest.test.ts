import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { effectScope, ref, type EffectScope } from 'vue';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import type { PowerPreview, Suggestion, SuggestResponse } from '../types';
import { useSuggest } from './useSuggest';

// Tauri's mocks stand in for Rust, holding each `suggest` until the test answers it, so the
// replies can land in any order. The bar is a stand-in that records what it is asked to show.

interface Asked {
  query: string;
  remote: boolean;
  answer: (items: Suggestion[], extra?: Partial<SuggestResponse>) => Promise<void>;
  fail: (message: string) => Promise<void>;
}

let asked: Asked[] = [];
let views: EffectScope[] = [];
beforeEach(() => {
  asked = [];
  vi.useFakeTimers();
  // The composable reads its timers off `window`; these follow the faked globals.
  vi.stubGlobal('window', {
    crypto: globalThis.crypto,
    setTimeout: (run: () => void, ms: number) => setTimeout(run, ms),
    clearTimeout: (id: number) => clearTimeout(id),
  });
  vi.stubGlobal('location', { pathname: '/', search: '' });
  vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  mockIPC((command, args) => {
    if (command === 'preview_power') return null;
    if (command !== 'suggest') return undefined;
    const { query, includeRemote } = args as { query: string; includeRemote: boolean };
    return new Promise((resolve, reject) => {
      asked.push({
        query,
        remote: includeRemote,
        answer: (items, extra = {}) => settle(() => resolve(reply(query, items, extra))),
        fail: (message) => settle(() => reject(message)),
      });
    });
  });
});
afterEach(() => {
  for (const view of views) view.stop();
  views = [];
  clearMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function settle(then: () => void) {
  then();
  await vi.advanceTimersByTimeAsync(0);
}

function reply(text: string, items: Suggestion[], extra: Partial<SuggestResponse>) {
  return { mode: 'search', items, notice: null, preselect: null, target: 'web', text, ...extra };
}

const web = (query: string) =>
  ({ kind: 'remote', label: query, query, target: 'web' }) as Suggestion;
const app = (label: string) => ({ kind: 'app', label, query: label, target: '' }) as Suggestion;

/** The bar as it types: `type` changes the text and asks again, as each keystroke does. */
function bar(shown: Suggestion[] = []) {
  const text = ref('');
  const notice = ref<string | null>(null);
  const applied: { typed: string; remote: boolean; labels: string[] }[] = [];
  const view = effectScope();
  views.push(view);
  const { scheduleSuggest } = view.run(() =>
    useSuggest({
      text: () => text.value,
      shown: () => shown,
      powerRow: ref<PowerPreview | null>(null),
      apply: (response, remote, typed) => {
        applied.push({ typed, remote, labels: response.items.map((item) => item.label) });
      },
      notice,
      trace: () => undefined,
    })
  )!;
  const type = async (next: string) => {
    text.value = next;
    scheduleSuggest();
    await vi.advanceTimersByTimeAsync(0);
  };
  /** The pause before the web suggestions are asked for. */
  const pause = () => vi.advanceTimersByTimeAsync(120);
  return { type, pause, applied, notice };
}

/** The latest ask for this text: local, or with the web suggestions. */
function ask(query: string, remote = false): Asked {
  const found = [...asked].reverse().find((each) => each.query === query && each.remote === remote);
  if (!found) throw new Error(`nothing asked for ${query} (remote ${remote})`);
  return found;
}

describe('asking for the bar’s results', () => {
  it('drops a local reply for older text that lands after the newer one', async () => {
    const view = bar();
    await view.type('a');
    await view.type('ab');
    await ask('ab').answer([app('Abacus')]);
    await ask('a').answer([app('Atlas')]);
    expect(view.applied).toEqual([{ typed: 'ab', remote: false, labels: ['Abacus'] }]);
  });

  it('ignores the local reply once the web one for the same text has landed', async () => {
    const view = bar();
    await view.type('ab');
    await view.pause();
    await ask('ab', true).answer([app('Abacus'), web('abba')]);
    await ask('ab').answer([app('Abacus')]);
    expect(view.applied).toEqual([{ typed: 'ab', remote: true, labels: ['Abacus', 'abba'] }]);
  });

  it('skips the web pass when the local reply says it would add nothing', async () => {
    const view = bar();
    await view.type('notepad');
    await ask('notepad').answer([app('Notepad')], { remote: false });
    await view.pause();
    expect(asked.map((each) => [each.query, each.remote])).toEqual([['notepad', false]]);
  });

  it('shows the web rows seen for a text again on backspacing to it', async () => {
    const view = bar();
    await view.type('ab');
    await ask('ab').answer([app('Abacus')]);
    await view.pause();
    await ask('ab', true).answer([app('Abacus'), web('abba')]);
    await view.type('abc');
    await view.type('ab');
    await ask('ab').answer([app('Abacus')]);
    expect(view.applied[view.applied.length - 1]).toEqual({
      typed: 'ab',
      remote: false,
      labels: ['Abacus', 'abba'],
    });
  });

  it('keeps up only the web rows that still match the new text', async () => {
    const view = bar([web('apple pie'), web('banana'), app('Apple Music'), web('Apricot')]);
    await view.type('ap');
    await ask('ap').answer([app('Apple Music')]);
    expect(view.applied).toEqual([
      { typed: 'ap', remote: false, labels: ['Apple Music', 'apple pie', 'Apricot'] },
    ]);
  });

  it('carries no web rows when none will follow', async () => {
    const view = bar([web('apple pie')]);
    await view.type('ap');
    await ask('ap').answer([app('Apple Music')], { remote: false });
    expect(view.applied).toEqual([{ typed: 'ap', remote: false, labels: ['Apple Music'] }]);
  });

  it('says why when the current text fails, and not when an older one does', async () => {
    const view = bar();
    await view.type('a');
    await view.type('ab');
    await ask('a').fail('Search is down');
    expect(view.notice.value).toBeNull();
    await ask('ab').fail('Search is down');
    expect(view.notice.value).toBe('Search is down');
  });
});

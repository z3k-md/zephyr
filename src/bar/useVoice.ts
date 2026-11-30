// Hold-to-talk. Rust owns the mic and the model; this shows the words as they arrive
// and, on release, runs them the way the matching key would.

import { nextTick, ref, watch, type Ref } from 'vue';
import { errorMessage, openUrl } from '../api';
import { googleUrl } from './google';
import type { Lineup } from './lineup';
import { parseVoice, type VoiceAction } from './voice';
import { useHold, type HoldFinal } from './voiceHold';

const HINTS: Record<VoiceAction, string> = {
  type: '',
  top: 'Open',
  search: 'Google',
  ask: 'AI Mode',
  cancel: 'Cancel',
};

const RESULT_WAIT_MS = 1500;

/** Keys a shortcut token can arrive as. */
const KEY_NAMES: Record<string, string[]> = {
  ctrl: ['control'],
  control: ['control'],
  alt: ['alt'],
  option: ['alt'],
  shift: ['shift'],
  meta: ['meta'],
  cmd: ['meta'],
  command: ['meta'],
  super: ['meta'],
  win: ['meta'],
  space: [' ', 'space'],
  enter: ['enter'],
  esc: ['escape'],
  escape: ['escape'],
};

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

export function useVoice(ctx: {
  query: Ref<string>;
  scope: { value: unknown };
  view: { value: string };
  notice: Ref<string | null>;
  /** The rows showing, the selected one, and the reply they were built from. */
  lineup: Pick<Lineup, 'rows' | 'selectedRow' | 'select' | 'reply' | 'asked'>;
  /** The text the last applied suggest reply was fetched for (`typedText()` at the time). */
  lastTyped: Ref<string>;
  typedText: () => string;
  /** The saved shortcut, or the default while settings haven't loaded. */
  shortcut: () => string;
  emojiOpen: () => boolean;
  /** Enter on the view that's up (shell, clipboard, emoji). False if it isn't mounted yet. */
  pressEnter: () => boolean;
  accept: () => Promise<void>;
  googleAiMode: () => Promise<void>;
  /** Esc from the root: drop a parked workspace and hide. */
  close: () => void;
  /** Clears the main bar's text, scope, selection and notice. */
  reset: () => void;
  /** Clears the text once a page has opened, as a successful Enter does. */
  clear: () => void;
  /** The bar just started listening; drop a move-cursor left by the held modifier. */
  onListen: () => void;
}) {
  const action = ref<VoiceAction>('top');
  const hint = ref(HINTS.top);
  const hold = useHold('bar', {
    began() {
      action.value = 'type';
      hint.value = HINTS.type;
      ctx.view.value = 'root';
      ctx.reset();
      ctx.onListen();
    },
    heard: show,
    final: onFinal,
  });
  const { phase, level, modelReady } = hold;
  // A hold that failed says why.
  watch(
    hold.outcome,
    (ended) => {
      if (ended?.outcome === 'error') ctx.notice.value = ended.message;
    },
    { flush: 'sync' }
  );

  function matchesShortcut(event: KeyboardEvent): boolean {
    const shortcut = ctx.shortcut();
    if (!shortcut) return false;
    const key = event.key.toLowerCase();
    const code = event.code.toLowerCase();
    return shortcut.split('+').some((part) => {
      const name = part.trim().toLowerCase();
      const aliases = KEY_NAMES[name];
      if (aliases) return aliases.includes(key) || aliases.includes(code);
      return key === name || code === `key${name}` || code === `digit${name}`;
    });
  }

  /** Swallow the held hotkey, and Esc cancels the hold. True when the bar should ignore it. */
  function onKey(event: KeyboardEvent): boolean {
    if (phase.value === 'idle') return false;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (!event.repeat) hold.cancel();
      return true;
    }
    if (matchesShortcut(event)) {
      event.preventDefault();
      event.stopImmediatePropagation();
      return true;
    }
    return false;
  }

  function show(text: string) {
    const parsed = parseVoice(text);
    action.value = parsed.action;
    hint.value = HINTS[parsed.action];
    // Clear the scope in the same turn as the text, so a bang is parsed again
    // instead of being typed in front of a chip that's already showing.
    ctx.scope.value = null;
    ctx.query.value = parsed.query;
  }

  async function waitForResults() {
    const deadline = performance.now() + RESULT_WAIT_MS;
    while (performance.now() < deadline) {
      const fetched = ctx.lastTyped.value === ctx.typedText();
      if (fetched && ctx.lineup.asked.value === ctx.query.value) return;
      await delay(30);
    }
  }

  async function runSearch() {
    const rows = ctx.lineup.rows.value;
    const index = rows.findIndex((row) => row.kind === 'query' && row.target === 'web');
    if (index >= 0) {
      ctx.lineup.select(index);
      await ctx.accept();
      return;
    }
    const text = ctx.query.value.trim();
    if (!text) return;
    try {
      await openUrl(googleUrl(text));
      ctx.clear();
    } catch (error) {
      ctx.notice.value = errorMessage(error);
    }
  }

  async function runAsk() {
    const rows = ctx.lineup.rows.value;
    const index = rows.findIndex((row) => row.kind === 'query' && row.target === 'web');
    if (index >= 0) ctx.lineup.select(index);
    else {
      const current = ctx.lineup.selectedRow.value;
      const searchable =
        !!current &&
        (current.kind === 'query' || current.kind === 'history' || current.kind === 'remote') &&
        current.target === 'web';
      if (!searchable) ctx.lineup.select(-1);
    }
    if (index >= 0 || ctx.lineup.reply.value?.target === 'web') {
      await ctx.googleAiMode();
      return;
    }
    const text = ctx.query.value.trim();
    if (!text) return;
    try {
      await openUrl(`${googleUrl(text)}&udm=50`);
      ctx.clear();
    } catch (error) {
      ctx.notice.value = errorMessage(error);
    }
  }

  /** Enter on a view the query already opened (the shell, clipboard, emoji). */
  async function runViewEnter(final: HoldFinal) {
    const deadline = performance.now() + RESULT_WAIT_MS;
    while (performance.now() < deadline) {
      if (final.stale()) return;
      if (ctx.pressEnter()) return;
      await delay(40);
    }
  }

  /** The hold's last words. Without a command word they wait in the box for Enter, like
   *  typed text; with one they run. */
  function onFinal(final: HoldFinal): void | Promise<void> {
    const parsed = parseVoice(final.text);
    action.value = parsed.action;
    hint.value = HINTS[parsed.action];
    if (parsed.action === 'cancel') {
      ctx.reset();
      ctx.close();
      return;
    }
    if (!parsed.query.trim()) return;
    show(final.text);
    if (parsed.action === 'type') return;
    return run(parsed.action, final);
  }

  async function run(spoken: VoiceAction, final: HoldFinal) {
    // Let the query watch turn a bang into a scope, or open the shell or clipboard.
    await nextTick();
    if (final.stale()) return;
    // An alias (or similar) already took the text and cleared the box.
    if (!ctx.query.value && ctx.view.value === 'root' && !ctx.emojiOpen()) return;
    if (spoken === 'top' && (ctx.view.value !== 'root' || ctx.emojiOpen())) {
      await runViewEnter(final);
      return;
    }
    if (ctx.view.value !== 'root') return;
    await waitForResults();
    if (final.stale()) return;
    if (spoken === 'search') await runSearch();
    else if (spoken === 'ask') await runAsk();
    else await ctx.accept();
  }

  return { phase, level, modelReady, hint, onKey, matchesShortcut };
}

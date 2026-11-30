// Hold-to-talk. Rust owns the mic and the model; this shows the words as they arrive
// and, on release, runs them the way the matching key would.

import { ref, watch, type Ref } from 'vue';
import { googleUrl } from './google';
import type { Became, Interpreter } from './interpreter';
import type { Lineup, RowAction } from './lineup';
import { parseVoice, type VoiceAction } from './voice';
import { useHold, type HoldFinal } from './voiceHold';

const HINTS: Record<VoiceAction, string> = {
  type: '',
  top: 'Open',
  search: 'Google',
  ask: 'AI Mode',
  cancel: 'Cancel',
};

/** How long a spoken command waits for its rows. A fetch that failed never brings any. */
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

export function useVoice(ctx: {
  /** What the spoken words become in the bar, and when their rows are in. */
  entry: Pick<Interpreter, 'enter' | 'rows' | 'emoji' | 'query'>;
  /** The rows showing, the selected one, and what Enter would do with it. */
  lineup: Pick<Lineup, 'rows' | 'selectedRow' | 'select' | 'reply' | 'on'>;
  /** Carries out what a row's key does. */
  perform: (action: RowAction | null) => Promise<void> | void;
  /** Enter in the view that took over the bar, or in the emoji grid, once it has mounted.
   *  Not pressed when `stale` says the words are no longer wanted. */
  enterInView: (stale: () => boolean) => Promise<void>;
  /** The saved shortcut, or the default while settings haven't loaded. */
  shortcut: () => string;
  notice: Ref<string | null>;
  /** A hold began: back to the main bar, cleared, with no move-cursor left by the held
   *  modifier. */
  began: () => void;
  /** "cancel": clears the bar and closes it. */
  cancel: () => void;
}) {
  const action = ref<VoiceAction>('top');
  const hint = ref(HINTS.top);
  const hold = useHold('bar', {
    began() {
      action.value = 'type';
      hint.value = HINTS.type;
      ctx.began();
    },
    heard: (text) => void show(text),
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

  /** Puts the words in the bar, and says what they became there. They go in out of any
   *  scope, so a spoken scope word is read again instead of typed behind the last one. */
  function show(text: string): Became {
    const parsed = parseVoice(text);
    action.value = parsed.action;
    hint.value = HINTS[parsed.action];
    return ctx.entry.enter(parsed.query, { unscoped: true });
  }

  function rowsOrDeadline(): Promise<void> {
    return new Promise((resolve) => {
      const timer = setTimeout(resolve, RESULT_WAIT_MS);
      void ctx.entry.rows().then(() => {
        clearTimeout(timer);
        resolve();
      });
    });
  }

  function webRow(): number {
    return ctx.lineup.rows.value.findIndex((row) => row.kind === 'query' && row.target === 'web');
  }

  /** "search": the web row, or Google itself when the rows have none. */
  async function runSearch() {
    const index = webRow();
    if (index >= 0) {
      ctx.lineup.select(index);
      await ctx.perform(ctx.lineup.on('enter'));
      return;
    }
    const text = ctx.entry.query.value.trim();
    if (text) await ctx.perform({ do: 'open', url: googleUrl(text), clears: 'all' });
  }

  /** "ask": Google's AI Mode for the words. */
  async function runAsk() {
    const index = webRow();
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
      await ctx.perform(ctx.lineup.on('shift+enter'));
      return;
    }
    const text = ctx.entry.query.value.trim();
    if (text) await ctx.perform({ do: 'open', url: `${googleUrl(text)}&udm=50`, clears: 'all' });
  }

  /** The hold's last words. Without a command word they wait in the box for Enter, like
   *  typed text; with one they run. */
  function onFinal(final: HoldFinal): void | Promise<void> {
    const parsed = parseVoice(final.text);
    action.value = parsed.action;
    hint.value = HINTS[parsed.action];
    if (parsed.action === 'cancel') {
      ctx.cancel();
      return;
    }
    if (!parsed.query.trim()) return;
    const became = show(final.text);
    if (parsed.action === 'type') return;
    return run(parsed.action, became, final);
  }

  /** Runs a spoken command on what its words became. */
  async function run(spoken: VoiceAction, became: Became, final: HoldFinal) {
    // An alias already took the words.
    if (became.kind === 'alias') return;
    // A view the words opened (the shell, clipboard) takes "open" as its Enter, and has
    // nothing to search.
    if (became.kind === 'view') {
      if (spoken === 'top') await ctx.enterInView(final.stale);
      return;
    }
    const grid = ctx.entry.emoji.value;
    if (!became.text && !grid) return;
    if (grid && spoken === 'top') {
      await ctx.enterInView(final.stale);
      return;
    }
    await rowsOrDeadline();
    if (final.stale()) return;
    if (spoken === 'search') await runSearch();
    else if (spoken === 'ask') await runAsk();
    else await ctx.perform(ctx.lineup.on('enter'));
  }

  return { phase, level, modelReady, hint, onKey, matchesShortcut };
}

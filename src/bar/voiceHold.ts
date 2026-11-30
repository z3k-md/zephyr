// A hold is one use of voice: the voice shortcut held to talk into the bar, or the dictate
// shortcut held or tapped to dictate into another app. Rust runs it and sends each window its
// own events for it. This keeps what a window shows of the hold (its phase, the mic level,
// the words so far, how it ended) and decides which final words are still wanted.

import { ref, shallowRef, type Ref, type ShallowRef } from 'vue';
import { voiceCancel } from '../api';
import { useEvent } from '../events';
import type { DictateOutcome } from '../types';

export type HoldPhase = 'idle' | 'listening' | 'finishing';

/** How a hold ended, when there is something to say about it. */
export interface HoldOutcome {
  outcome: Exclude<DictateOutcome, 'empty' | 'cancelled'>;
  /** Why it failed, as the app put it; null for the rest. */
  message: string | null;
}

/** The words a hold in the bar ended with. */
export interface HoldFinal {
  text: string;
  /** True once the hold was cancelled or a newer one began: stop acting on the words. */
  stale(): boolean;
}

export interface HoldOptions {
  /** The level to draw, from the one drawn now and the mic's new sample. Without it the
   *  sample is drawn as it is. */
  level?: (drawn: number, sample: number) => number;
  /** A hold began. */
  began?: () => void;
  /** The words so far changed. */
  heard?: (text: string) => void;
  /**
   * The bar's hold ended with words to act on. The hold stays in `finishing`, deaf to late
   * partials, until this returns or the promise it returns settles. Not called for a hold
   * that was cancelled or heard nothing.
   */
  final?: (final: HoldFinal) => void | Promise<void>;
}

export interface Hold {
  /** `finishing` lasts from letting go until the words have been dealt with. */
  readonly phase: Readonly<Ref<HoldPhase>>;
  /** The mic level, 0 to 1. Zero unless listening. */
  readonly level: Readonly<Ref<number>>;
  /** The words heard so far. Empty when a hold begins; partials outside one are ignored. */
  readonly words: Readonly<Ref<string>>;
  /** False while the speech model is still loading. Listening has already started by then. */
  readonly modelReady: Readonly<Ref<boolean>>;
  /** Dictation was tapped, so it listens until the shortcut is pressed again. */
  readonly latched: Readonly<Ref<boolean>>;
  /** How the last hold ended: a dictation pasted or copied, or a hold that failed. An empty
   *  or cancelled one leaves it as it was. Null again once the next hold is listening. */
  readonly outcome: Readonly<ShallowRef<HoldOutcome | null>>;
  /** The pill is up: from a dictation's first event until its window is hidden. */
  readonly up: Readonly<Ref<boolean>>;
  /** Esc: the hold is over here at once, and the final words on their way are dropped.
   *  Nothing to do when idle. */
  cancel(): void;
}

function clamp(sample: number): number {
  return Number.isFinite(sample) ? Math.min(1, Math.max(0, sample)) : 0;
}

/**
 * The hold as one window sees it: the bar's (the `voice-*` events) or the dictation pill's
 * (`dictate-*`). Call it in a view's setup; it stops listening when the view unmounts.
 */
export function useHold(family: 'bar' | 'pill', options: HoldOptions = {}): Hold {
  const phase = ref<HoldPhase>('idle');
  const level = ref(0);
  const words = ref('');
  const modelReady = ref(true);
  const latched = ref(false);
  const outcome = shallowRef<HoldOutcome | null>(null);
  const up = ref(false);
  /** Which hold this is. Bumped by each new one and by Esc, so older final words go stale. */
  let current = 0;
  /** Esc asked to drop the final words that are about to arrive. */
  let dropFinal = false;
  /** The final words are being acted on. */
  let settling = false;
  // The bar acts on the words itself, so its hold is over when it has, not when Rust is.
  const actsHere = family === 'bar';

  function setPhase(next: HoldPhase) {
    phase.value = next;
    if (next !== 'listening') level.value = 0;
  }

  function begin() {
    current += 1;
    dropFinal = false;
    settling = false;
    words.value = '';
    level.value = 0;
    setPhase('listening');
    options.began?.();
  }

  /** Rust is done with the hold. The bar's lasts until its final words are dealt with. */
  function rest() {
    if (actsHere && (settling || phase.value === 'finishing')) return;
    setPhase('idle');
  }

  function onState(state: HoldPhase, ready: boolean, tapped: boolean) {
    modelReady.value = ready;
    latched.value = tapped;
    if (state !== 'idle') up.value = true;
    if (state === 'listening') {
      outcome.value = null;
      // A repeat of `listening` is the speech model becoming ready mid-hold, not a new hold.
      if (phase.value !== 'listening') begin();
      // The bar takes the repeat for the end: its mic and partials go until the final words.
      else if (actsHere) rest();
    } else if (state === 'finishing') {
      // The bar has let go of a hold it cancelled; Rust is still winding that one down.
      if (!actsHere || phase.value !== 'idle') setPhase('finishing');
    } else {
      rest();
    }
  }

  function onLevel(sample: number) {
    if (phase.value !== 'listening') return;
    level.value = options.level ? options.level(level.value, sample) : clamp(sample);
  }

  function onPartial(text: string) {
    if (phase.value === 'idle' || settling) return;
    words.value = text;
    options.heard?.(text);
  }

  function onFinal(text: string, cancelled: boolean) {
    const mine = current;
    if (dropFinal) {
      dropFinal = false;
      setPhase('idle');
      return;
    }
    settling = true;
    const settle = () => {
      if (current !== mine) return;
      settling = false;
      setPhase('idle');
    };
    if (cancelled || !text.trim() || !options.final) {
      settle();
      return;
    }
    setPhase('finishing');
    let acting: void | Promise<void>;
    try {
      acting = options.final({ text, stale: () => current !== mine });
    } catch (error) {
      settle();
      throw error;
    }
    if (acting) void acting.finally(settle);
    else settle();
  }

  function onEnded(how: DictateOutcome, message: string | null) {
    if (how === 'empty' || how === 'cancelled') return;
    if (how === 'error') {
      if (message?.trim()) outcome.value = { outcome: how, message };
      return;
    }
    outcome.value = { outcome: how, message: null };
  }

  /** The pill's window is hidden: cleared, so the next show doesn't flash the last hold. */
  function onHidden() {
    up.value = false;
    outcome.value = null;
    words.value = '';
    setPhase('idle');
  }

  function cancel() {
    if (phase.value === 'idle') return;
    dropFinal = true;
    current += 1;
    settling = false;
    if (phase.value === 'listening') void voiceCancel().catch(() => undefined);
    setPhase('idle');
  }

  if (family === 'bar') {
    void useEvent('voice-state', (next) => onState(next.state, next.modelReady, false));
    void useEvent('voice-level', (heard) => onLevel(heard.level));
    void useEvent('voice-partial', (partial) => onPartial(partial.text));
    void useEvent('voice-final', (final) => onFinal(final.text, final.cancelled));
    void useEvent('voice-error', (error) => onEnded('error', error.message));
  } else {
    void useEvent('dictate-state', (next) => onState(next.state, next.modelReady, next.latched));
    void useEvent('dictate-level', (heard) => onLevel(heard.level));
    void useEvent('dictate-partial', (partial) => onPartial(partial.text ?? ''));
    void useEvent('dictate-done', (done) => onEnded(done.outcome, done.message));
    void useEvent('dictate-hidden', onHidden);
  }

  return { phase, level, words, modelReady, latched, outcome, up, cancel };
}

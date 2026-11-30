// What the dictation pill draws. Rust owns the mic, the shortcut and the window; the hold
// follows its events, and this turns the hold into the pill's words.

import { computed, type ComputedRef, type Ref } from 'vue';
import { useHold } from '../bar/voiceHold';

/** Rising follows the mic faster than falling, so a peak still reads. */
const RISE = 0.55;
const FALL = 0.28;

function clampLevel(level: number): number {
  if (!Number.isFinite(level)) return 0;
  return Math.min(1, Math.max(0, level));
}

/** The next drawn mic level. `previous` is what the pill is showing now. */
export function smoothLevel(previous: number, sample: number): number {
  const from = clampLevel(previous);
  const to = clampLevel(sample);
  const alpha = to > from ? RISE : FALL;
  return from + (to - from) * alpha;
}

/** The lines a finished dictation leaves up. The permission line matches Settings ›
 *  Clipboard's "Allow pasting". */
const OUTCOMES = {
  pasted: 'Inserted',
  copied: 'Copied: the window changed',
  needsPermission: 'Copied. Allow pasting in Settings',
};

export interface Pill {
  /** The line a finished dictation leaves up, in place of everything below. An empty or
   *  cancelled one says nothing new. */
  outcome: ComputedRef<string | null>;
  /** The pill shows the dictation going on: from its first event until the window hides. */
  live: ComputedRef<boolean>;
  /** The mic level to draw, 0 to 1. */
  level: Readonly<Ref<number>>;
  /** The words so far, with line breaks as `\n`. Blank is nothing. */
  transcript: ComputedRef<string>;
  /** What stands in for a transcript that hasn't started. */
  standing: ComputedRef<{ text: string; note: string | null } | null>;
  /** How to finish: let go, or for a tapped dictation the keys that end it. Enter and Esc
   *  come from the Windows keyboard hook; a Mac finishes with the shortcut. */
  hint: ComputedRef<string>;
}

/** The pill for the dictation in progress. Call it in the view's setup. */
export function usePill(mac: boolean): Pill {
  const hold = useHold('pill', { level: smoothLevel });

  const outcome = computed(() => {
    const ended = hold.outcome.value;
    if (!ended) return null;
    return ended.outcome === 'error' ? (ended.message?.trim() ?? null) : OUTCOMES[ended.outcome];
  });
  const live = computed(() => outcome.value == null && hold.up.value);
  const transcript = computed(() => {
    const text = hold.words.value.replace(/\r\n/g, '\n').replace(/\r/g, '\n');
    return text.trim() ? text : '';
  });
  const standing = computed(() => {
    if (transcript.value) return null;
    return { text: 'Listening…', note: hold.modelReady.value ? null : 'Loading speech model…' };
  });
  const hint = computed(() => {
    if (hold.phase.value === 'finishing') return 'Inserting…';
    if (hold.phase.value !== 'listening') return '';
    if (!hold.latched.value) return 'Release to insert';
    return mac ? 'Press the shortcut again to insert' : 'Enter to insert · Esc to cancel';
  });

  return { outcome, live, level: hold.level, transcript, standing, hint };
}

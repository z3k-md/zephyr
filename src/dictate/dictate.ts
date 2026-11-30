// Copy and levels for the dictation pill. Rust owns the mic, the shortcut and the
// window; this only decides what the pill says.

import type { DictateOutcome, DictatePhase } from '../types';

/** Rising follows the mic faster than falling, so a peak still reads. */
const RISE = 0.55;
const FALL = 0.28;

/** The transcript as the pill shows it, with line breaks as `\n`. Blank is nothing. */
export function transcriptText(text: string): string {
  const normalized = text.replace(/\r\n/g, '\n').replace(/\r/g, '\n');
  return normalized.trim() ? normalized : '';
}

/**
 * Held release, a latched finish, or the insert that follows. Idle says nothing. Enter and
 * Esc come from the Windows keyboard hook; a Mac finishes with the shortcut.
 */
export function dictateHint(phase: DictatePhase, latched: boolean, mac: boolean): string {
  if (phase === 'finishing') return 'Inserting…';
  if (phase === 'listening') {
    if (!latched) return 'Release to insert';
    return mac ? 'Press the shortcut again to insert' : 'Enter to insert · Esc to cancel';
  }
  return '';
}

/** What stands in for a transcript that hasn't started. */
export function listeningCopy(modelReady: boolean): { text: string; note: string | null } {
  return {
    text: 'Listening…',
    note: modelReady ? null : 'Loading speech model…',
  };
}

/**
 * The line a finished hold shows. Empty and cancelled keep whatever is already
 * on screen. The permission line matches Settings › Clipboard's "Allow pasting".
 */
export function outcomeMessage(outcome: DictateOutcome, message: string | null): string | null {
  switch (outcome) {
    case 'pasted':
      return 'Inserted';
    case 'copied':
      return 'Copied: the window changed';
    case 'needsPermission':
      return 'Copied. Allow pasting in Settings';
    case 'error': {
      const text = message?.trim() ?? '';
      return text ? text : null;
    }
    case 'empty':
    case 'cancelled':
      return null;
  }
}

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

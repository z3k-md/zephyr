// Reading "timer 120", "timer 5m", "timer 1h30m tea", "focus 50m" and "focus deep work" into
// a length and a name, how a running timer's time left reads, and the rows the bar lists for
// them. Pure: the clock is passed in.

import type { Countdown, SuggestionRow } from '../types';

/** The longest timer the app takes (countdown.rs MAX_SECONDS): a week. */
export const MAX_TIMER_SECONDS = 7 * 24 * 3600;

/** The lengths offered under a bare "timer". */
export const TIMER_PRESETS = [300, 600, 900];

/** The lengths offered under a bare "focus": 25, 50 and 90 minutes. */
export const FOCUS_PRESETS = [25 * 60, 50 * 60, 90 * 60];

/** What "focus deep work" uses when Settings hasn't loaded. Settings' own default matches. */
export const DEFAULT_FOCUS_SECONDS = 25 * 60;

export interface TimerAsk {
  /** None for a bare "timer", which offers the presets. */
  seconds: number | null;
  label: string;
}

export interface FocusAsk {
  /** A typed length. None for a bare "focus" (the presets) or a name with no length (the default). */
  seconds: number | null;
  label: string;
}

const UNITS: Record<string, number> = {
  h: 3600,
  hr: 3600,
  hrs: 3600,
  hour: 3600,
  hours: 3600,
  m: 60,
  min: 60,
  mins: 60,
  minute: 60,
  minutes: 60,
  s: 1,
  sec: 1,
  secs: 1,
  second: 1,
  seconds: 1,
};

/** "120" (seconds), "5m", "1h 30m", "1.5h", "90 sec", "2:30", "1:02:03" → seconds. */
export function parseDuration(text: string): number | null {
  const trimmed = text.trim().toLowerCase();
  if (!trimmed) return null;
  if (/^\d+$/.test(trimmed)) return Number(trimmed);
  if (/^\d+(?::[0-5]?\d){1,2}$/.test(trimmed)) {
    return trimmed.split(':').reduce((total, part) => total * 60 + Number(part), 0);
  }
  const part = /(\d+(?:\.\d+)?)\s*([a-z]+)[\s,]*/y;
  let total = 0;
  let matched = 0;
  part.lastIndex = 0;
  while (part.lastIndex < trimmed.length) {
    const match = part.exec(trimmed);
    if (!match) return null;
    const scale = UNITS[match[2]];
    if (!scale) return null;
    total += Number(match[1]) * scale;
    matched++;
  }
  return matched ? Math.round(total) : null;
}

/** What "timer …" asks for, or null when the text isn't a timer command. */
export function parseTimer(typed: string): TimerAsk | null {
  const match = /^\s*timer(?:\s+(.*))?$/i.exec(typed);
  if (!match) return null;
  const rest = (match[1] ?? '').trim();
  if (!rest) return { seconds: null, label: '' };
  // The longest run of words that reads as a length; the words after it name the timer.
  const words = rest.split(/\s+/);
  for (let end = words.length; end > 0; end--) {
    const seconds = parseDuration(words.slice(0, end).join(' '));
    if (seconds !== null) {
      if (seconds < 1 || seconds > MAX_TIMER_SECONDS) return null;
      return { seconds, label: words.slice(end).join(' ') };
    }
  }
  return null;
}

/**
 * What "focus …" asks for, or null when the text isn't a focus command. A name with no
 * length (`focus deep work`) leaves `seconds` empty so the caller uses the default; a
 * length that doesn't fit a timer is null rather than a name.
 */
export function parseFocus(typed: string): FocusAsk | null {
  const match = /^\s*focus(?:\s+(.*))?$/i.exec(typed);
  if (!match) return null;
  const rest = (match[1] ?? '').trim();
  if (!rest) return { seconds: null, label: '' };
  const words = rest.split(/\s+/);
  for (let end = words.length; end > 0; end--) {
    const seconds = parseDuration(words.slice(0, end).join(' '));
    if (seconds !== null) {
      if (seconds < 1 || seconds > MAX_TIMER_SECONDS) return null;
      return { seconds, label: words.slice(end).join(' ') };
    }
  }
  return { seconds: null, label: rest };
}

/** A length in words: "45 seconds", "5 minutes", "1h 30m", "2m 15s". */
export function timerLength(seconds: number): string {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const secs = seconds % 60;
  if (!hours && !secs) return minutes === 1 ? '1 minute' : `${minutes} minutes`;
  if (!hours && !minutes) return secs === 1 ? '1 second' : `${secs} seconds`;
  return [hours && `${hours}h`, minutes && `${minutes}m`, secs && `${secs}s`]
    .filter(Boolean)
    .join(' ');
}

/** Time left on a clock face: "4:05", "1:02:09". */
export function timeLeft(seconds: number): string {
  const left = Math.max(0, Math.ceil(seconds));
  const hours = Math.floor(left / 3600);
  const minutes = Math.floor((left % 3600) / 60);
  const secs = String(left % 60).padStart(2, '0');
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${secs}` : `${minutes}:${secs}`;
}

function runningRow(timer: Countdown, now: number): SuggestionRow {
  const left = timeLeft(timer.at - now / 1000);
  const name = timer.focus
    ? timer.label || `${timerLength(timer.seconds)} focus`
    : timer.label || `${timerLength(timer.seconds)} timer`;
  return {
    kind: 'timerPending',
    label: `${name} · ${left}`,
    query: '',
    target: '',
    hint: timer.focus ? 'Enter ends' : 'Enter cancels',
    keyHints: [{ keys: 'enter', label: timer.focus ? 'ends' : 'cancels' }],
    section: timer.focus ? 'focus' : 'timer',
    icon: timer.focus ? 'glyph:focus' : 'glyph:clock',
    timer: { id: timer.id, seconds: timer.seconds, label: timer.label, focus: timer.focus },
  };
}

function startRow(seconds: number, label: string, focus: boolean): SuggestionRow {
  const noun = focus ? 'focus' : 'timer';
  return {
    kind: 'timer',
    label: `Start a ${timerLength(seconds)} ${noun}${label ? ` · ${label}` : ''}`,
    query: '',
    target: '',
    hint: 'Start',
    section: focus ? 'focus' : 'timer',
    icon: focus ? 'glyph:focus' : 'glyph:clock',
    timer: { seconds, label, focus },
  };
}

/** A bare "focus" offers the presets; a name with no length uses the one saved in Settings. */
function focusLengths(ask: FocusAsk, saved: number | undefined): number[] {
  if (ask.seconds !== null) return [ask.seconds];
  if (!ask.label) return FOCUS_PRESETS;
  return [saved && saved >= 1 && saved <= MAX_TIMER_SECONDS ? saved : DEFAULT_FOCUS_SECONDS];
}

/**
 * Timer and focus rows to lead the list with, and which one takes Enter (null leaves it).
 * `typed` is the text the results are for and `focusSeconds` the length saved in Settings.
 * `now` gives the time in ms, and is only asked when a running timer is listed.
 */
export function timerRows(
  typed: string,
  running: Countdown[],
  focusSeconds: number | undefined,
  now: () => number
): { rows: SuggestionRow[]; preselect: number | null } {
  const text = typed.trim();
  const ask = parseTimer(typed);
  const focusAsk = parseFocus(typed);
  const timers = [...running].sort((a, b) => a.at - b.at);
  const rows: SuggestionRow[] = [];

  // A running focus session sits above the presets of a bare "focus".
  if (!text || focusAsk) {
    for (const timer of timers) {
      if (timer.focus) rows.push(runningRow(timer, now()));
    }
  }
  let preselect: number | null = null;
  if (focusAsk) {
    const bare = focusAsk.seconds === null && focusAsk.label === '';
    const start = focusLengths(focusAsk, focusSeconds).map((seconds) =>
      startRow(seconds, focusAsk.label, true)
    );
    // A bare "focus" may be for an app or a system setting, so its presets don't take Enter.
    if (bare) {
      rows.push(...start);
    } else {
      rows.unshift(...start);
      preselect = 0;
    }
  }

  const timerStart = rows.length;
  if (!text || ask) {
    for (const timer of timers) {
      if (!timer.focus) rows.push(runningRow(timer, now()));
    }
  }
  if (ask) {
    const start = (ask.seconds === null ? TIMER_PRESETS : [ask.seconds]).map((seconds) =>
      startRow(seconds, ask.label, false)
    );
    const at = rows.length;
    rows.push(...start);
    // The start row takes Enter, ahead of running timers.
    if (at > timerStart) rows.splice(timerStart, 0, ...rows.splice(at));
    preselect = timerStart;
  }

  return { rows, preselect };
}

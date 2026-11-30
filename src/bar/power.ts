// Power rows ("shutdown in 30m"): a pending schedule with its countdown, what the typed
// text would do, and a few delays under a plain "shutdown". Pure: the clock is passed in.

import type { PowerPreview, Snapshot, SuggestionRow } from '../types';

const POWER_ICONS: Record<string, string> = {
  shutdown: 'glyph:power',
  restart: 'glyph:restart',
  sleep: 'glyph:moon',
  lock: 'glyph:lock',
  sign_out: 'glyph:signout',
  firmware: 'glyph:chip',
};
const POWER_LABELS: Record<string, string> = {
  shutdown: 'Shut down',
  restart: 'Restart',
  sleep: 'Sleep',
  lock: 'Lock',
  sign_out: 'Sign out',
  firmware: 'Restart to BIOS',
};
const POWER_NAMES: Record<string, string> = {
  shutdown: 'Shutting down',
  restart: 'Restarting',
  sleep: 'Sleeping',
  lock: 'Locking',
  sign_out: 'Signing out',
  firmware: 'Restarting to BIOS',
};

/** What tells one power command from another while it waits for its second Enter. */
export function powerKey(preview: PowerPreview): string {
  return `${preview.action}:${preview.at ?? 'now'}`;
}

function untilText(at: number, now: number): string {
  const left = Math.max(0, at - Math.floor(now / 1000));
  // Rounded up to the minute first, so 1h 59m 30s reads "2h", not "1h 60m".
  const total = Math.ceil(left / 60);
  const hours = Math.floor(total / 60);
  const minutes = total % 60;
  const span = hours ? `${hours}h${minutes ? ` ${minutes}m` : ''}` : `${minutes || 1}m`;
  if (left < 3600) return `in ${span}`;
  const time = new Date(at * 1000).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  return `at ${time}, in ${span}`;
}

/**
 * The power rows, and which one takes Enter: only a command named outright ("shutdown").
 * `armed` is the key of the command waiting for its second Enter. `now` gives the time in
 * ms, and is only asked when a row shows it.
 */
export function powerRows(
  pending: Snapshot['power'] | undefined,
  preview: PowerPreview | null,
  armed: string,
  now: () => number
): { rows: SuggestionRow[]; preselect: number | null } {
  const rows: SuggestionRow[] = [];
  if (pending) {
    rows.push({
      kind: 'powerPending',
      label: `${POWER_NAMES[pending.action] ?? 'Scheduled'} ${untilText(pending.at, now())}`,
      query: '',
      target: '',
      hint: 'Enter cancels',
      keyHints: [{ keys: 'enter', label: 'cancels' }],
      section: 'power',
      icon: POWER_ICONS[pending.action] ?? 'glyph:power',
    });
  }
  if (preview && !(preview.cancel && !pending)) {
    const waiting = armed === powerKey(preview);
    rows.push({
      kind: 'power',
      label: preview.label,
      query: '',
      target: '',
      hint: waiting
        ? 'Enter again to confirm'
        : preview.cancel
          ? 'Cancel'
          : preview.at
            ? 'Schedule'
            : 'Run',
      keyHints: waiting ? [{ keys: 'enter', label: 'again to confirm' }] : undefined,
      section: 'power',
      icon: POWER_ICONS[preview.action] ?? 'glyph:power',
      power: preview,
    });
    // Under a plain "shutdown", a few timers, so it's clear they exist. They're cancelable
    // from the top of the bar, so they skip the second Enter.
    if (!preview.at && !preview.cancel && preview.action !== 'lock') {
      const seconds = Math.floor(now() / 1000);
      for (const [delay, words] of [
        [300, '5 minutes'],
        [900, '15 minutes'],
        [3600, '1 hour'],
      ] as const) {
        rows.push({
          kind: 'power',
          label: `${POWER_LABELS[preview.action]} in ${words}`,
          query: '',
          target: '',
          hint: 'Schedule',
          section: 'power',
          icon: 'glyph:clock',
          power: {
            ...preview,
            label: `${POWER_LABELS[preview.action]} in ${words}`,
            at: seconds + delay,
            confirm: false,
            exact: false,
          },
        });
      }
    }
  }
  const named = rows.findIndex((row) => row.kind === 'power' && row.power?.exact);
  return { rows, preselect: named >= 0 ? named : null };
}

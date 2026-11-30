import { getSnapshot } from './api';
import { live } from './live';
import type { Snapshot } from './types';

// This window's copy of the settings: one fetch and one subscription for the whole window,
// started by main.ts before any view loads. Everything in the window reads it here.

// The reply to a save that the window took before the event carrying the same settings.
let ahead: Snapshot | null = null;

const settings = live('state-changed', getSnapshot, {
  // That event, when it is the next to arrive, changes nothing: the window has what it carries.
  merge(next, before) {
    const taken = ahead;
    ahead = null;
    const repeat =
      taken !== null && before === taken && JSON.stringify(next) === JSON.stringify(taken);
    return repeat ? taken : next;
  },
});

/** The settings as the app last saved them; null until they load. Replaced whole on every
 *  change, never edited in place. */
export const snapshot = settings.current;

/**
 * Loads the settings, once per window however many ask. Resolves to them once they're in,
 * and rejects with why they couldn't be read; changes keep arriving either way.
 */
export function loadSnapshot(): Promise<Snapshot> {
  return settings.load();
}

/**
 * Takes the reply to a save as the settings, ahead of the event the app sends with the same
 * ones. For settings/saves.ts, which decides whether a reply is still news.
 */
export function takeReply(reply: Snapshot): void {
  ahead = reply;
  settings.current.value = reply;
}

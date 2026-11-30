import { getSnapshot } from './api';
import { live } from './live';
import type { Snapshot } from './types';

// This window's copy of the settings: one fetch and one subscription for the whole window,
// started by main.ts before any view loads. Everything in the window reads it here.

const settings = live('state-changed', getSnapshot);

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

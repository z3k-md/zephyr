// Where the bar opens when it's summoned: back where it was, in the parked workspace, or
// fresh on the main bar. Pure, so the bar only applies the answer.

/** Views that stick: every open lands back in one until Esc leaves it. */
export const WORKSPACES = ['typing', 'shell'];

// After this long hidden, the bar opens fresh on the main bar instead of where it was.
const FRESH_AFTER_MS = 5 * 60 * 1000;

/** How long the main bar keeps its text when Settings hasn't loaded. */
const DEFAULT_RESUME_SECONDS = 120;

export interface SummonState {
  /** How long the bar has been hidden, in ms; null when it hasn't been hidden yet. */
  hiddenMs: number | null;
  /** Settings > General, or null until settings have loaded. */
  settings: { returnToMode: boolean; resumeSeconds?: number } | null;
  /** The view showing when the bar was hidden ('root' for the main bar). */
  view: string;
  /** The parked workspace, or '' with none. */
  parked: string;
  /** The search is narrowed to one kind of result. */
  scoped: boolean;
  query: string;
}

export type Opening =
  /** Start over on the main bar. `forget` also clears the workspace the app remembers. */
  | { open: 'fresh'; forget: boolean }
  /** Still inside a view (a workspace, or a picker mid-search): reopen right there. */
  | { open: 'view' }
  /** From the main bar, back into the parked workspace. */
  | { open: 'workspace'; id: string }
  /** The main bar. `keep` leaves its text and scope; `refresh` asks for its rows again. */
  | { open: 'root'; keep: boolean; refresh: boolean };

export function whereToOpen(at: SummonState): Opening {
  const hidden = at.hiddenMs ?? 0;
  // Hidden over five minutes: start over, as with returning to modes turned off.
  const stale = hidden > FRESH_AFTER_MS;
  if (stale || (at.settings && !at.settings.returnToMode)) {
    return { open: 'fresh', forget: stale && at.parked !== '' };
  }
  if (at.view !== 'root') return { open: 'view' };
  if (WORKSPACES.includes(at.parked)) return { open: 'workspace', id: at.parked };
  // The main bar keeps its text only briefly.
  const limit = (at.settings?.resumeSeconds ?? DEFAULT_RESUME_SECONDS) * 1000;
  const recent = at.hiddenMs !== null && limit > 0 && hidden < limit;
  // A scoped search (files, apps, settings, notes) sticks until something is picked.
  const picker = at.scoped || /^!(note|notes)\b/i.test(at.query);
  const keep = recent || picker;
  // The empty bar's list changes while hidden (apps found after startup, a launch, a
  // search), and the text is unchanged, so nothing else would refresh it.
  return { open: 'root', keep, refresh: !keep || !at.query };
}

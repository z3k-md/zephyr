// The views, in one table. Each takes over the bar except Notes, which opens its own windows.
// Workspaces stick: every open lands back in one until Esc leaves it, and "Back to …" names
// it. The rows are in the order the empty bar offers them on a fresh install.

interface ViewSpec {
  id: string;
  /** Opens its own windows instead of taking over the bar. */
  windows?: true;
  /** A workspace's name, as "Back to …" reads. */
  workspace?: string;
}

const VIEWS = [
  { id: 'clip' },
  { id: 'notes', windows: true },
  { id: 'network' },
  { id: 'resources' },
  { id: 'sound' },
  { id: 'shell', workspace: 'Shell' },
  { id: 'typing', workspace: 'typing test' },
] as const satisfies readonly ViewSpec[];

export type ViewId = (typeof VIEWS)[number]['id'];
/** A view that takes over the bar. */
export type BarViewId = Exclude<ViewId, 'notes'>;

const SPECS: readonly ViewSpec[] = VIEWS;

/** Every view, in the order a fresh install offers them. */
export const VIEW_IDS: readonly ViewId[] = VIEWS.map((spec) => spec.id);

export function isView(id: string): id is ViewId {
  return SPECS.some((spec) => spec.id === id);
}

/** A view that takes over the bar, so it shows in it and is counted each time it opens. */
export function isBarView(id: string): id is BarViewId {
  return SPECS.some((spec) => spec.id === id && !spec.windows);
}

const WORKSPACES = new Map(
  SPECS.flatMap((spec) => (spec.workspace ? [[spec.id, spec.workspace] as const] : []))
);

export function isWorkspace(id: string): id is BarViewId {
  return WORKSPACES.has(id);
}

/** A workspace's name, or '' for anything else. */
export function workspaceName(id: string): string {
  return WORKSPACES.get(id) ?? '';
}

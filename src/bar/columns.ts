// The keyboard as a knob box: each channel owns a column of keys, the top row turning it up,
// the home row down and the bottom row muting it, so a level is one key away without picking
// the channel first. Keys are matched by where they sit (event.code), not what they type, so
// the columns hold on any layout.

/** Up, down and mute, a column per channel (mixer.rs MAX_CHANNELS is 9). */
const ROWS = {
  up: ['KeyQ', 'KeyW', 'KeyE', 'KeyR', 'KeyT', 'KeyY', 'KeyU', 'KeyI', 'KeyO'],
  down: ['KeyA', 'KeyS', 'KeyD', 'KeyF', 'KeyG', 'KeyH', 'KeyJ', 'KeyK', 'KeyL'],
  mute: ['KeyZ', 'KeyX', 'KeyC', 'KeyV', 'KeyB', 'KeyN', 'KeyM', 'Comma', 'Period'],
} as const;

export type ColumnAction = keyof typeof ROWS;

export const COLUMN_ACTIONS: ColumnAction[] = ['up', 'down', 'mute'];

/** The column and action a key press means, or null if it isn't a column key. */
export function columnKey(code: string): { column: number; action: ColumnAction } | null {
  for (const action of COLUMN_ACTIONS) {
    const column = (ROWS[action] as readonly string[]).indexOf(code);
    if (column >= 0) return { column, action };
  }
  return null;
}

/** The keycap for a column's key, as it reads on a US keyboard: "Q", ",". */
export function columnLabel(column: number, action: ColumnAction): string {
  const code = ROWS[action][column] ?? '';
  if (code === 'Comma') return ',';
  if (code === 'Period') return '.';
  return code.replace(/^Key/, '');
}

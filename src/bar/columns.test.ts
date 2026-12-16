import { describe, expect, it } from 'vitest';
import { columnKey, columnLabel } from './columns';

describe('columnKey', () => {
  it('reads the three rows as up, down and mute', () => {
    expect(columnKey('KeyQ')).toEqual({ column: 0, action: 'up' });
    expect(columnKey('KeyD')).toEqual({ column: 2, action: 'down' });
    expect(columnKey('KeyV')).toEqual({ column: 3, action: 'mute' });
  });

  it('reaches the ninth column', () => {
    expect(columnKey('KeyO')).toEqual({ column: 8, action: 'up' });
    expect(columnKey('KeyL')).toEqual({ column: 8, action: 'down' });
    expect(columnKey('Period')).toEqual({ column: 8, action: 'mute' });
  });

  it('ignores keys outside the columns', () => {
    expect(columnKey('KeyP')).toBeNull();
    expect(columnKey('Digit1')).toBeNull();
    expect(columnKey('Slash')).toBeNull();
  });
});

describe('columnLabel', () => {
  it('names the keycaps', () => {
    expect(columnLabel(0, 'up')).toBe('Q');
    expect(columnLabel(2, 'down')).toBe('D');
    expect(columnLabel(7, 'mute')).toBe(',');
  });
});

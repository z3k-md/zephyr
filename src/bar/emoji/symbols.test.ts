import { describe, expect, it } from 'vitest';
import { SYMBOLS } from './symbols';

const REQUIRED = [
  '—',
  '–',
  '…',
  '“',
  '”',
  '‘',
  '’',
  '«',
  '»',
  '•',
  '·',
  '©',
  '®',
  '™',
  '°',
  '§',
  '¶',
  '†',
  '⌘',
  '⌥',
  '⇧',
  '⌃',
  '⏎',
  '⌫',
  '⇥',
  '⎋',
  '←',
  'α',
  '½',
  '✓',
  '✗',
  '€',
];

describe('SYMBOLS', () => {
  it('holds the common signs, each named and listed once', () => {
    expect(new Set(SYMBOLS.map((symbol) => symbol.char)).size).toBe(SYMBOLS.length);
    for (const symbol of SYMBOLS) {
      expect(symbol.name.length).toBeGreaterThan(0);
      if (symbol.entity) expect(symbol.entity).toMatch(/^&[A-Za-z][A-Za-z0-9]*;$/);
    }
    const chars = new Set(SYMBOLS.map((symbol) => symbol.char));
    for (const char of REQUIRED) expect(chars.has(char)).toBe(true);
  });
});

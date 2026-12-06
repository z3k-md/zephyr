import { describe, expect, it } from 'vitest';
import { accentsFor } from './accents';

const chars = (input: string, row: 'lower' | 'upper' = 'lower') =>
  accentsFor(input)
    ?.[row].map((accent) => accent.char)
    .join('');

describe('accentsFor', () => {
  it.each([
    'i accent',
    'i accents',
    'i accent characters',
    'i accent marks',
    'i accented',
    'i variants',
    'accents i',
    'accent for i',
    'accents on i',
    '  I   ACCENT  ',
  ])('reads %s', (input) => {
    expect(accentsFor(input)?.letter).toBe('i');
  });

  it.each(['i', 'accent', 'accents', 'ia accent', 'q accent', 'i accent 2', 'accent mark'])(
    'leaves %s alone',
    (input) => {
      expect(accentsFor(input)).toBeNull();
    }
  );

  it('lists each letter by code point, Latin-1 first', () => {
    expect(chars('e accent')).toBe('èéêëēĕėęě');
    expect(chars('e accent', 'upper')).toBe('ÈÉÊËĒĔĖĘĚ');
    expect(chars('i accent')).toBe('ìíîïĩīĭįı');
    expect(chars('i accent', 'upper')).toBe('ÌÍÎÏĨĪĬĮİ');
    expect(chars('o accent')).toBe('òóôõöøōŏőœ');
    expect(chars('s accent')).toBe('ßśŝşšș');
    expect(chars('s accent', 'upper')).toBe('ŚŜŞŠȘẞ');
  });

  it('puts the uppercase row first when the letter was typed uppercase', () => {
    expect(accentsFor('E accent')?.upperFirst).toBe(true);
    expect(accentsFor('e accent')?.upperFirst).toBe(false);
  });

  it('gives the codes to type each one', () => {
    const [grave, acute] = accentsFor('e accent')!.lower;
    expect(acute).toEqual({
      char: 'é',
      name: 'Latin small letter e with acute',
      unicode: 'U+00E9',
      alt: '0233',
      option: '⌥E e',
    });
    expect(grave.option).toBe('⌥` e');
    expect(accentsFor('E accent')!.upper[1].option).toBe('⌥E ⇧E');
    expect(accentsFor('e accent')!.lower[8]).toMatchObject({
      char: 'ě',
      alt: null,
      option: null,
    });
    expect(accentsFor('s accent')!.lower.find((a) => a.char === 'š')?.alt).toBe('0154');
    expect(accentsFor('c accent')!.lower[0]).toMatchObject({
      char: 'ç',
      alt: '0231',
      option: '⌥C',
    });
  });
});

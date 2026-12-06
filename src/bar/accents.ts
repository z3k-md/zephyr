// Accented letters typed in the bar: "i accent", "e accents", "accents for o". Each letter's
// variants come lowercase and uppercase, with how to type them: an Alt code on Windows, an
// Option sequence on a Mac, and the Unicode code point everywhere.

export interface Accent {
  char: string;
  /** "Latin small letter e with acute". */
  name: string;
  /** "U+00E9". */
  unicode: string;
  /** "0233", typed as Alt+0233 on the number pad; null when Windows has none. */
  alt: string | null;
  /** "⌥E E" on a US Mac keyboard; null when there's no Option sequence for it. */
  option: string | null;
}

export interface AccentAnswer {
  letter: string;
  lower: Accent[];
  upper: Accent[];
  /** The letter was typed uppercase, so the uppercase row comes first. */
  upperFirst: boolean;
}

const MARKS: Record<string, string> = {
  '̀': 'grave',
  '́': 'acute',
  '̂': 'circumflex',
  '̃': 'tilde',
  '̄': 'macron',
  '̆': 'breve',
  '̇': 'dot above',
  '̈': 'diaeresis',
  '̊': 'ring above',
  '̋': 'double acute',
  '̌': 'caron',
  '̦': 'comma below',
  '̧': 'cedilla',
  '̨': 'ogonek',
};

/** Letters with no decomposition, keyed by the plain letter they're looked up under. */
const EXTRAS: Record<string, [char: string, name: string][]> = {
  a: [
    ['æ', 'Latin small letter ae'],
    ['Æ', 'Latin capital letter AE'],
  ],
  d: [
    ['ð', 'Latin small letter eth'],
    ['Ð', 'Latin capital letter eth'],
    ['đ', 'Latin small letter d with stroke'],
    ['Đ', 'Latin capital letter D with stroke'],
  ],
  h: [
    ['ħ', 'Latin small letter h with stroke'],
    ['Ħ', 'Latin capital letter H with stroke'],
  ],
  i: [['ı', 'Latin small letter dotless i']],
  l: [
    ['ł', 'Latin small letter l with stroke'],
    ['Ł', 'Latin capital letter L with stroke'],
  ],
  o: [
    ['ø', 'Latin small letter o with stroke'],
    ['Ø', 'Latin capital letter O with stroke'],
    ['œ', 'Latin small ligature oe'],
    ['Œ', 'Latin capital ligature OE'],
  ],
  s: [
    ['ß', 'Latin small letter sharp s'],
    ['ẞ', 'Latin capital letter sharp s'],
  ],
  t: [
    ['þ', 'Latin small letter thorn'],
    ['Þ', 'Latin capital letter thorn'],
  ],
};

/** Windows-1252 places outside Latin-1, which take their own Alt codes. */
const CP1252: Record<string, number> = {
  Š: 0x8a,
  Œ: 0x8c,
  Ž: 0x8e,
  š: 0x9a,
  œ: 0x9c,
  ž: 0x9e,
  Ÿ: 0x9f,
};

/** The Option key's dead keys on a US Mac keyboard, and the letters each one takes. */
const DEAD_KEYS: Record<string, { key: string; letters: string }> = {
  grave: { key: '`', letters: 'aeiou' },
  acute: { key: 'E', letters: 'aeiou' },
  circumflex: { key: 'I', letters: 'aeiou' },
  tilde: { key: 'N', letters: 'ano' },
  diaeresis: { key: 'U', letters: 'aeiouy' },
};

/** Letters with an Option key of their own. */
const OPTION_LETTERS: Record<string, string> = {
  å: '⌥A',
  Å: '⌥⇧A',
  æ: "⌥'",
  Æ: "⌥⇧'",
  ç: '⌥C',
  Ç: '⌥⇧C',
  ø: '⌥O',
  Ø: '⌥⇧O',
  œ: '⌥Q',
  Œ: '⌥⇧Q',
  ß: '⌥S',
};

const TABLE = buildTable();

const KEYWORD = '(?:accents?|accented|accent\\s+marks?|diacritics?|variants?)';
const TRAILER = '(?:\\s+(?:characters?|chars?|letters?|marks?))?';
const AFTER = new RegExp(`^([a-z])\\s+${KEYWORD}${TRAILER}$`, 'i');
const BEFORE = new RegExp(`^${KEYWORD}\\s+(?:(?:for|on)\\s+)?([a-z])$`, 'i');

/** The accent card `input` asks for, or null when it isn't one. */
export function accentsFor(input: string): AccentAnswer | null {
  const text = input.trim().replace(/\s+/g, ' ');
  const typed = AFTER.exec(text)?.[1] ?? BEFORE.exec(text)?.[1];
  if (!typed) return null;
  const letter = typed.toLowerCase();
  const found = TABLE.get(letter);
  if (!found) return null;
  return { letter, ...found, upperFirst: typed !== letter };
}

function buildTable(): Map<string, { lower: Accent[]; upper: Accent[] }> {
  const table = new Map<string, { lower: Accent[]; upper: Accent[] }>();
  const add = (base: string, accent: Accent) => {
    const letter = base.toLowerCase();
    const entry = table.get(letter) ?? { lower: [], upper: [] };
    (base === letter ? entry.lower : entry.upper).push(accent);
    table.set(letter, entry);
  };

  const points: number[] = [];
  for (let point = 0xc0; point <= 0x17f; point++) points.push(point);
  for (let point = 0x218; point <= 0x21b; point++) points.push(point);
  for (const point of points) {
    const char = String.fromCodePoint(point);
    const [base, ...rest] = [...char.normalize('NFD')];
    const marks = rest.map((mark) => MARKS[mark]);
    if (!/^[a-z]$/i.test(base) || !marks.length || marks.some((mark) => !mark)) continue;
    const small = base === base.toLowerCase();
    const name = `Latin ${small ? 'small' : 'capital'} letter ${base} with ${marks.join(' and ')}`;
    add(base, accent(char, name, optionFor(base, marks)));
  }
  for (const [letter, extras] of Object.entries(EXTRAS)) {
    for (const [char, name] of extras) {
      add(char === char.toLowerCase() ? letter : letter.toUpperCase(), accent(char, name, null));
    }
  }

  for (const entry of table.values()) {
    entry.lower.sort(byCodePoint);
    entry.upper.sort(byCodePoint);
  }
  return table;
}

function accent(char: string, name: string, option: string | null): Accent {
  const point = char.codePointAt(0) ?? 0;
  const windows = point >= 0xa0 && point <= 0xff ? point : CP1252[char];
  return {
    char,
    name,
    unicode: `U+${point.toString(16).toUpperCase().padStart(4, '0')}`,
    alt: windows === undefined ? null : String(windows).padStart(4, '0'),
    option: option ?? OPTION_LETTERS[char] ?? null,
  };
}

function optionFor(base: string, marks: string[]): string | null {
  if (marks.length !== 1) return null;
  const dead = DEAD_KEYS[marks[0]];
  if (!dead || !dead.letters.includes(base.toLowerCase())) return null;
  const letter = base === base.toLowerCase() ? base : `⇧${base}`;
  return `⌥${dead.key} ${letter}`;
}

function byCodePoint(a: Accent, b: Accent): number {
  return (a.char.codePointAt(0) ?? 0) - (b.char.codePointAt(0) ?? 0);
}

// The scope vocabulary. A scope narrows the search to one kind of result. It can be typed
// (`!f budget`), spoken ("file budget"), or picked from its row, a hotkey or an alias
// (`scope:files`). The bar's words for them are all here; Rust keeps its own triggers, the
// ones deep links accept.

/** A search narrowed to one kind of result. It shows as a label before the text, and is
 *  sent to Rust as the bang it stands for: Files as `!f`. */
export interface Scope {
  bang: string;
  name: string;
}

interface ScopeWords extends Scope {
  /** What follows `scope:` in its row, and in a hotkey's or an alias's target. */
  id: string;
  /** The words that enter it after a `!`. */
  typed: string[];
  /** The first words that enter it when spoken, as long as more words follow. */
  spoken: string[];
  /** Its row among the commands, and the names typing offers that row for. */
  label: string;
  icon: string;
  names: string[];
}

const SCOPES: ScopeWords[] = [
  {
    id: 'files',
    bang: 'f',
    name: 'Files',
    typed: ['f', 'file', 'files'],
    spoken: ['file', 'files'],
    label: 'Search files',
    icon: 'glyph:folder',
    names: ['files', 'file', 'find file', 'folders'],
  },
  {
    id: 'bookmarks',
    bang: 'bm',
    name: 'Bookmarks',
    typed: ['bm', 'bookmark', 'bookmarks'],
    spoken: ['bookmark', 'bookmarks'],
    label: 'Search bookmarks',
    icon: 'glyph:link',
    names: ['bookmarks', 'bookmark'],
  },
  {
    id: 'settings',
    bang: 'set',
    name: 'Settings',
    typed: ['set', 'settings'],
    spoken: ['setting', 'settings'],
    label: 'Search settings',
    icon: 'glyph:gear',
    names: ['settings', 'setting', 'preferences'],
  },
  {
    id: 'apps',
    bang: 'app',
    name: 'Apps',
    typed: ['app', 'apps'],
    spoken: ['app', 'apps'],
    label: 'Search apps',
    icon: 'glyph:grid',
    names: ['apps', 'applications'],
  },
  {
    id: 'emoji',
    bang: 'emoji',
    name: 'Emoji',
    typed: ['emoji'],
    spoken: ['emoji'],
    label: 'Emoji',
    icon: 'glyph:sparkle',
    names: ['emoji', 'emojis', 'symbols'],
  },
];

/** Spoken first words that open a view or search notes instead of narrowing: the prefix
 *  typing would use for each. */
const SPOKEN_VIEWS: Record<string, string> = {
  clipboard: '!clip ',
  clip: '!clip ',
  note: '!note ',
  shell: '> ',
  terminal: '> ',
};

function scopeOf(words: ScopeWords): Scope {
  return { bang: words.bang, name: words.name };
}

const BY_TYPED = new Map<string, Scope>();
const BY_ID = new Map<string, Scope>();
const SPOKEN = new Map<string, string>(Object.entries(SPOKEN_VIEWS));
for (const words of SCOPES) {
  // One object per scope, so the bar can tell a scope entered again from a new one.
  const scope = scopeOf(words);
  BY_ID.set(words.id, scope);
  for (const word of words.typed) BY_TYPED.set(word, scope);
  for (const word of words.spoken) SPOKEN.set(word, `!${words.bang} `);
}

/** The scope a word typed after `!` enters: `f`, `file` and `files` are all Files. */
export function typedScope(word: string): Scope | undefined {
  return BY_TYPED.get(word.toLowerCase());
}

/** The scope a row, a hotkey or an alias names: `files` for `scope:files`. A typed word
 *  works here too. */
export function scopeNamed(id: string): Scope | undefined {
  return BY_ID.get(id) ?? BY_TYPED.get(id);
}

/** What a spoken first word stands for, as the prefix typing would use: "file" is `!f `. */
export function spokenPrefix(word: string): string | undefined {
  return SPOKEN.get(word.toLowerCase());
}

/** A scope's row among the commands, by its id. */
export function scopeCommand(id: string): {
  id: string;
  label: string;
  icon: string;
  names: string[];
} {
  const words = SCOPES.find((scope) => scope.id === id)!;
  return { id: `scope:${words.id}`, label: words.label, icon: words.icon, names: words.names };
}

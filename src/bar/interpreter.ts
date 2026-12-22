// What a piece of text becomes when it enters the bar, wherever it comes from: typing, a
// link, a hotkey, a row, the mic. An alias fires, a scope is entered, a view opens with the
// rest of the text, or the text is searched as it is. That is worked out at once and handed
// back, and the rows for what is left are asked for. No DOM and no calls out: the bar passes
// in how a view opens, how an alias's target runs and how rows are fetched.

import { computed, ref, shallowRef, type ComputedRef, type Ref, type ShallowRef } from 'vue';
import type { Binding, Snapshot } from '../types';
import { isEmojiColon, takeEmojiScope } from './emoji/query';
import { scopedText } from './lineup';
import { flattenQueryNewlines } from './queryField';
import { bindingForAlias, splitTarget } from './rows';
import { scopeNamed, typedScope, type Scope } from './scopes';

/** What the interpreter needs done for it. */
export interface InterpreterPorts {
  /** Settings, for the aliases the user set. */
  snapshot: () => Snapshot | null;
  /** The view that's up; `root` is the main bar. Aliases fire only there. */
  view: () => string;
  /** Opens a view or runs a command by its id, handing it `text`. */
  open: (id: string, text: string) => void;
  /** Runs what an alias names when that is an app, a bookmark, a settings page or a group. */
  fire: (binding: Binding) => void;
  /** Other text went into the box than it held, whatever became of it. */
  entered: () => void;
  /** Asks for the rows of what is now in the box. */
  fetch: () => void;
  /** Puts the caret in the box, after a row or a hotkey changed what it holds. */
  focus: () => void;
}

/** What a piece of text became. */
export type Became =
  /** An alias fired: its app, page or command ran, the box is empty, and the bar is where
   *  it was. */
  | { kind: 'alias'; binding: Binding }
  /** The search is narrowed to `scope`, and `text` is searched inside it. */
  | { kind: 'scope'; scope: Scope; text: string }
  /** The view `id` took over the bar, handed `text`; the box is empty. */
  | { kind: 'view'; id: string; text: string }
  /** `text` is searched on the main bar as it is. */
  | { kind: 'search'; text: string };

export interface Interpreter {
  /** The text in the box, once anything it stood for has been taken out of it. */
  readonly query: Readonly<Ref<string>>;
  /** The kind of result the search is narrowed to, if any. */
  readonly scope: Readonly<ShallowRef<Scope | null>>;
  /** The text is an emoji search (`:fire`, or anything in the Emoji scope), which the grid
   *  answers: no rows are fetched for it. */
  readonly emoji: ComputedRef<boolean>;

  /**
   * Text arrives in the box, replacing what was there. Newlines become spaces. Text that
   * is already there is left alone: it is not looked at again and nothing is fetched.
   * `unscoped` takes the bar out of its scope first, so `enter('', { unscoped: true })`
   * clears the bar and `enter(query.value, { unscoped: true })` only drops the scope.
   * `link` is text from a zephyr:// link, which nobody typed: it may enter a scope, but
   * never fires an alias or opens a view, so it is searched or left in the box as text. It
   * stays link text until other text replaces it: the user's first edit.
   */
  enter(text: string, options?: { unscoped?: boolean; link?: boolean }): Became;
  /**
   * A row, a click or a hotkey opens something by its id: a view (`shell`, `clip`), a
   * command (`update`), a scope (`scope:files`) or `ip`, which types itself in. The box is
   * emptied. The shell is handed `text`, or what was in the box without it.
   */
  open(id: string, text?: string): void;
  /** Enter on `!sh`, `!shell` or `!type`: the view opens without the space that would open
   *  it while typing. Null when the text is none of them, or is a link's, so Enter is the
   *  rows'. */
  submit(): Became | null;
  /** Resolves once the rows on screen are the ones for what is in the box. At once when
   *  they already are, or when the emoji grid answers instead. */
  rows(): Promise<void>;
  /** The bar is showing the rows fetched for `typed` (the text behind its scope's bang). */
  shown(typed: string): void;
}

// > opens the shell at once; !sh and !shell wait for a space so !shop still works.
const SHELL_PREFIX = /^\s*(?:>|!(?:sh|shell)(?:\s|$))\s*/i;

export function createInterpreter(bar: InterpreterPorts): Interpreter {
  const query = ref('');
  const scope = shallowRef<Scope | null>(null);
  const emoji = computed(
    () => scope.value?.bang === 'emoji' || (!scope.value && isEmojiColon(query.value))
  );
  /** What the rows on screen were fetched for. */
  let shownFor: string | null = null;
  /** The box holds a link's text, which the user hasn't edited yet. */
  let linked = false;
  let waiting: (() => void)[] = [];

  const typed = () => scopedText(scope.value, query.value);

  /** Lets go of whoever waits for the rows, if they are in. */
  function release() {
    if (!emoji.value && shownFor !== typed()) return;
    for (const done of waiting.splice(0)) done();
  }

  /** Runs `change`, then fetches rows if it left other text or another scope behind. */
  function settle<T>(entering: string, change: () => T): T {
    const before = { query: query.value, scope: scope.value };
    const result = change();
    const retyped = entering !== before.query;
    const rescoped = scope.value !== before.scope && scope.value?.bang !== 'emoji';
    if (retyped) bar.entered();
    if ((retyped && !emoji.value) || rescoped) bar.fetch();
    release();
    return result;
  }

  /** What the box holds now, with nothing left in it to take out. */
  function standing(): Became {
    const text = query.value;
    return scope.value ? { kind: 'scope', scope: scope.value, text } : { kind: 'search', text };
  }

  function enterScope(id: string) {
    scope.value = scopeNamed(id) ?? null;
    bar.focus();
  }

  /** The shell takes the text along as its command, without a pasted prompt. */
  function handed(id: string, text: string): string {
    return id === 'shell' ? text.trim().replace(/^\$\s+/, '') : '';
  }

  function view(id: string, text: string): Became {
    query.value = '';
    bar.open(id, text);
    return { kind: 'view', id, text };
  }

  /** Runs an alias's target, with `rest` for a view that takes text. */
  function run(binding: Binding, rest: string): Became {
    const { kind, value: id } = splitTarget(binding.target);
    query.value = '';
    if (kind !== 'view') {
      bar.fire(binding);
      return { kind: 'alias', binding };
    }
    const text = handed(id, rest);
    bar.open(id, text);
    // A command (the update check, the color picker) leaves the bar where it was.
    return bar.view() === 'root' ? { kind: 'alias', binding } : { kind: 'view', id, text };
  }

  /**
   * An alias, a scope and a view are each looked for again in what the one before left.
   * A direct alias fires as soon as it is typed. A view's or scope's, typed and then a
   * space, goes into it with whatever follows. An app's or a bookmark's waits for Enter:
   * its row tops the list instead.
   */
  function interpret(entered: string, link: boolean): Became {
    let text = entered;
    for (;;) {
      if (!link && !scope.value && bar.view() === 'root') {
        const direct = bindingForAlias(bar.snapshot(), text);
        if (direct?.direct && text.trim() === text) {
          if (!direct.target.startsWith('scope:')) return run(direct, '');
          enterScope(direct.target.slice(6));
          text = '';
          continue;
        }
        const spaced = /^(\S+) (.*)$/s.exec(text);
        const binding = spaced ? bindingForAlias(bar.snapshot(), spaced[1]) : undefined;
        if (spaced && binding && !binding.direct) {
          if (binding.target.startsWith('view:')) return run(binding, spaced[2]);
          if (binding.target.startsWith('scope:')) {
            enterScope(binding.target.slice(6));
            text = spaced[2];
            continue;
          }
        }
      }
      if (!scope.value) {
        const banged = /^!([a-z]+)\s+(.*)$/is.exec(text);
        const named = banged ? typedScope(banged[1]) : undefined;
        if (banged && named) {
          scope.value = named;
          text = banged[2];
          continue;
        }
        // `!emoji` is a scope wherever it sits in the text.
        const emojis = takeEmojiScope(text);
        if (emojis) {
          scope.value = scopeNamed('emoji') ?? null;
          text = emojis.query;
          continue;
        }
      }
      if (!link) {
        if (/^!type$/i.test(text.trim()) && text.endsWith(' ')) return view('typing', '');
        const shell = SHELL_PREFIX.exec(text);
        if (shell && (text.trimStart().startsWith('>') || /\s$/.test(shell[0]))) {
          return view('shell', text.slice(shell[0].length));
        }
        const clip = /^!clip(?:\s+(.*))?$/i.exec(text);
        if (clip) return view('clip', clip[1] ?? '');
      }
      query.value = text;
      return standing();
    }
  }

  function enter(text: string, options: { unscoped?: boolean; link?: boolean } = {}): Became {
    const flat = flattenQueryNewlines(text);
    return settle(flat, () => {
      if (options.unscoped) scope.value = null;
      if (flat === query.value) return standing();
      linked = !!options.link;
      return interpret(flat, linked);
    });
  }

  function open(id: string, text?: string) {
    if (id === 'ip') {
      enter('ip');
      bar.focus();
      return;
    }
    settle('', () => {
      const had = text ?? query.value;
      query.value = '';
      linked = false;
      if (id.startsWith('scope:')) enterScope(id.slice(6));
      else bar.open(id, handed(id, had));
    });
  }

  function submit(): Became | null {
    if (linked) return null;
    const word = query.value.trim();
    const id = /^!(?:sh|shell)$/i.test(word) ? 'shell' : /^!type$/i.test(word) ? 'typing' : null;
    return id ? settle('', () => view(id, '')) : null;
  }

  function rows(): Promise<void> {
    if (emoji.value || shownFor === typed()) return Promise.resolve();
    return new Promise((resolve) => waiting.push(resolve));
  }

  function shown(text: string) {
    shownFor = text;
    release();
  }

  return { query, scope, emoji, enter, open, submit, rows, shown };
}

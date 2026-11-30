import { expect, test } from 'vitest';
import { readFile, readdir } from 'node:fs/promises';
import { join, relative, resolve } from 'node:path';
import ts from 'typescript';

// Rust and the page name the same commands and events. Nothing else checks it: a name on one
// side only is a command that fails or an event nobody hears.

const RUST = resolve('src-tauri/src');
const WEB = resolve('src');

/**
 * Emit calls that take the event's name from a variable, by file, with the names they can
 * send. An entry with no names is a call that isn't an event at all.
 */
const PASSED_IN = {
  'bar/view.rs': {
    names: ['clipboard-shown', 'bar-open', 'bar-input', 'sound-open'],
    why: 'open sends the event its view names',
  },
  'voice/session.rs': {
    names: [
      'voice-state',
      'voice-level',
      'voice-partial',
      'voice-final',
      'voice-error',
      'dictate-state',
      'dictate-level',
      'dictate-partial',
      'dictate-done',
    ],
    why: 'emit and emit_pill send the name their caller hands them',
  },
  'calendar/refresh.rs': {
    names: [],
    why: "host.emit is the refresh's own trait; calendar/live.rs sends it as `calendar`",
  },
};

async function filesUnder(dir, extensions) {
  const entries = await readdir(dir, { recursive: true, withFileTypes: true });
  return entries
    .filter((entry) => entry.isFile() && extensions.some((ext) => entry.name.endsWith(ext)))
    .map((entry) => join(entry.parentPath, entry.name));
}

const slashed = (root, file) => relative(root, file).replaceAll('\\', '/');

/** Where the string, raw string or char literal starting at `at` ends, or `at` if none does. */
function literalEnd(rust, at) {
  const raw = /^r(#*)"/.exec(rust.slice(at, at + 20));
  if (raw && !/\w/.test(rust[at - 1] ?? '')) {
    const close = rust.indexOf(`"${raw[1]}`, at + raw[0].length);
    return close < 0 ? rust.length : close + 1 + raw[1].length;
  }
  if (rust[at] === '"') {
    let end = at + 1;
    while (end < rust.length && rust[end] !== '"') end += rust[end] === '\\' ? 2 : 1;
    return end + 1;
  }
  // 'a' and '\n' are chars; 'a alone is a lifetime.
  const char = /^'(?:\\(?:u\{[^}]*\}|x..|.)|[^\\'])'/.exec(rust.slice(at, at + 14));
  return char ? at + char[0].length : at;
}

/** Rust with its comments blanked, so a name in one isn't read as a name sent. */
function withoutComments(rust) {
  let out = '';
  let at = 0;
  while (at < rust.length) {
    const end = literalEnd(rust, at);
    if (end > at) {
      out += rust.slice(at, end);
      at = end;
    } else if (rust.startsWith('//', at)) {
      const line = rust.indexOf('\n', at);
      at = line < 0 ? rust.length : line;
    } else if (rust.startsWith('/*', at)) {
      const close = rust.indexOf('*/', at + 2);
      at = close < 0 ? rust.length : close + 2;
    } else {
      out += rust[at];
      at += 1;
    }
  }
  return out;
}

/** The arguments of the call whose `(` is just before `from`, split at its own commas. */
function callArguments(rust, from) {
  const args = [];
  let depth = 0;
  let start = from;
  for (let at = from; at < rust.length; at += 1) {
    const end = literalEnd(rust, at);
    if (end > at) {
      at = end - 1;
      continue;
    }
    const char = rust[at];
    if ('([{'.includes(char)) depth += 1;
    else if (')]}'.includes(char)) {
      if (depth === 0) {
        args.push(rust.slice(start, at).trim());
        return args;
      }
      depth -= 1;
    } else if (char === ',' && depth === 0) {
      args.push(rust.slice(start, at).trim());
      start = at + 1;
    }
  }
  return args;
}

/** Every event name Rust emits, and the files with an emit call that takes its name from a
 *  variable. */
async function rustEvents() {
  const names = new Set();
  const passedIn = new Map();
  for (const file of await filesUnder(RUST, ['.rs'])) {
    const path = slashed(RUST, file);
    const rust = withoutComments(await readFile(file, 'utf8'));
    // emit, emit_to, emit_filter and their _str forms; the target comes first in the _to ones.
    for (const call of rust.matchAll(/\.emit(?:_str)?(_to|_filter)?\(/g)) {
      const args = callArguments(rust, call.index + call[0].length);
      const name = args[call[1] === '_to' ? 1 : 0] ?? '';
      const literal = /^"([^"\\]*)"$/.exec(name);
      if (literal) names.add(literal[1]);
      else passedIn.set(path, [...(passedIn.get(path) ?? []), name]);
    }
    for (const name of PASSED_IN[path]?.names ?? []) {
      expect(rust, `${path} no longer names "${name}"; take it out of PASSED_IN`).toContain(
        `"${name}"`
      );
      names.add(name);
    }
  }
  return { names: [...names].sort(), passedIn };
}

function parse(path, text) {
  return ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true);
}

/** The keys of the Events interface in src/events.ts. */
async function pageEvents() {
  const source = parse('events.ts', await readFile(join(WEB, 'events.ts'), 'utf8'));
  const events = source.statements.find(
    (statement) => ts.isInterfaceDeclaration(statement) && statement.name.text === 'Events'
  );
  return events.members.map((member) => member.name.text).sort();
}

/** The commands in lib.rs's generate_handler! list, without their module paths. */
async function rustCommands() {
  const rust = withoutComments(await readFile(join(RUST, 'lib.rs'), 'utf8'));
  const list = /generate_handler!\[([^\]]*)\]/.exec(rust)[1];
  return list
    .split(',')
    .map((entry) => entry.trim().split('::').at(-1))
    .filter(Boolean)
    .sort();
}

/** The names api.ts and log.ts pass to invoke. */
async function pageCommands() {
  const names = new Set();
  for (const file of ['api.ts', 'log.ts']) {
    const visit = (node) => {
      if (ts.isCallExpression(node) && node.expression.getText() === 'invoke') {
        const [name] = node.arguments;
        expect(ts.isStringLiteralLike(name), `${file}: ${node.getText()}`).toBe(true);
        names.add(name.text);
      }
      ts.forEachChild(node, visit);
    };
    visit(parse(file, await readFile(join(WEB, file), 'utf8')));
  }
  return [...names].sort();
}

test('every command Rust handles is one the page calls, and the other way round', async () => {
  const rust = await rustCommands();
  const page = await pageCommands();
  expect(rust.length).toBeGreaterThan(100);
  expect(
    rust.filter((name) => !page.includes(name)),
    'in generate_handler!, never called from api.ts or log.ts'
  ).toEqual([]);
  expect(
    page.filter((name) => !rust.includes(name)),
    'called from the page, missing from generate_handler!'
  ).toEqual([]);
});

test('commands leave the page through api.ts and events reach it through events.ts', async () => {
  // The two lists above are only whole while nothing calls Tauri around them. log.ts sends
  // its own command, so that a failure to log isn't logged again.
  const doors = {
    '@tauri-apps/api/core': ['api.ts', 'log.ts'],
    '@tauri-apps/api/event': ['events.ts'],
  };
  const strays = [];
  for (const file of await filesUnder(WEB, ['.ts', '.vue'])) {
    const path = slashed(WEB, file);
    if (path.includes('.test.')) continue;
    const text = await readFile(file, 'utf8');
    for (const [module, allowed] of Object.entries(doors)) {
      if (text.includes(`'${module}'`) && !allowed.includes(path)) {
        strays.push(`${path} imports ${module}`);
      }
    }
  }
  expect(strays).toEqual([]);
});

test('every event Rust emits is in Events, and the other way round', async () => {
  const rust = await rustEvents();
  const page = await pageEvents();
  // A name the scan can't read has to be listed, and a listing has to still be needed.
  expect(
    [...rust.passedIn.keys()].sort(),
    `emit calls that take their name from a variable (${[...rust.passedIn]
      .map(([path, names]) => `${path}: ${names.join(', ')}`)
      .join('; ')}); PASSED_IN lists what each can send`
  ).toEqual(Object.keys(PASSED_IN).sort());
  expect(rust.names.length).toBeGreaterThan(20);
  expect(
    rust.names.filter((name) => !page.includes(name)),
    'emitted by Rust, missing from Events in src/events.ts'
  ).toEqual([]);
  expect(
    page.filter((name) => !rust.names.includes(name)),
    'in Events, never emitted by Rust'
  ).toEqual([]);
});

// The bar's lineup: the rows on offer, which one is selected, and what Enter, the other row
// keys and the action menu would do with it. Every source of rows is merged here, and the
// selection follows its row as the list changes under it. No DOM and no calls out: the bar
// passes in what it knows, draws the rows, and carries out the actions.

import { computed, ref, shallowRef, watch, type ComputedRef, type Ref, type ShallowRef } from 'vue';
import { isMac } from '../keys';
import type {
  Agenda,
  PortUse,
  PowerPreview,
  Snapshot,
  SuggestionRow,
  SuggestResponse,
} from '../types';
import type { PastAnswer } from './answerHistory';
import { agendaLeads, agendaRows, calendarDay, enterAction, soonRow } from './calendar';
import { googleUrl } from './google';
import { powerKey, powerRows } from './power';
import { bindingTarget, buildRows, rowKey } from './rows';
import { timerRows } from './timers';

/** What the lineup is built from. Each is read when it's needed, so a change redraws the rows. */
export interface LineupSources {
  /** Settings and live state from the app. */
  snapshot: () => Snapshot | null;
  /** The time in ms. Countdowns and meetings are placed against it; it is read only while
   *  a row shows one, so a clock behind it redraws nothing else. */
  now: () => number;
  /** The text in the search box. */
  query: () => string;
  /** The kind of result the search is narrowed to, if any. */
  scope: () => { bang: string } | null;
  /** The parked workspace's name, or '' with none parked. */
  parkedName: () => string;
  /** What the typed text would do as a power command. */
  power: () => PowerPreview | null;
  /** The meetings Rust fetched. */
  agenda: () => Agenda | null;
  /** Answers copied before, newest first. */
  pastAnswers: () => PastAnswer[];
  /** Something is drawn over the rows (the emoji grid), so none of them can be picked. */
  covered: () => boolean;
  /** The file preview is open beside the rows. */
  previewing: () => boolean;
}

/** A row waiting for a second Enter: a power command, or quitting the process on a port. */
export type Armed = { kind: 'power'; key: string } | { kind: 'port'; pid: number; force: boolean };

/** What the bar clears once a link has opened. */
export type Clears = 'nothing' | 'text' | 'textAndNotice' | 'all';

/** What a key or a menu entry does, for the bar to carry out. */
export type RowAction =
  /** Copies and closes; an answer is also kept, to show under the next one. */
  | { do: 'copy'; text: string; remember?: { question: string; answer: string } }
  /** The first Enter of two: the row waits, and `notice` says so. */
  | { do: 'arm'; arm: Armed; notice: string | null }
  | { do: 'showProcess'; pid: number }
  | { do: 'quitProcess'; pid: number; name: string; force: boolean }
  /** Opens a view or runs a command by its id. */
  | { do: 'view'; id: string }
  | { do: 'open'; url: string; clears: Clears }
  | { do: 'settings' }
  | { do: 'startTimer'; seconds: number; label: string; focus: boolean }
  | { do: 'cancelTimer'; id: number; focus: boolean }
  | { do: 'power'; preview: PowerPreview }
  | { do: 'cancelPower' }
  | { do: 'note'; id: string | undefined }
  | { do: 'newNote'; text: string }
  /** Sends text the way Enter on it would; `interpret` off searches it as it is. */
  | { do: 'run'; text: string; interpret: boolean }
  /** `front` switches to a running app instead of starting another. */
  | { do: 'launch'; appId: string; window: 'front' | 'new' | 'private' }
  | { do: 'switch'; handle: number }
  | { do: 'closeWindow'; handle: number }
  | { do: 'quitApp'; appId: string; name: string }
  | { do: 'setting'; id: string }
  | { do: 'file'; path: string }
  | { do: 'reveal'; path: string }
  /** Copies and stays open. */
  | { do: 'copyPath'; path: string }
  | { do: 'preview' }
  /** Opens Settings on the row's hotkey and alias. */
  | { do: 'bind'; target: string; label: string };

/** One line of the action menu. */
export interface RowMenuItem {
  label: string;
  /** Its key, as a spec for the Keys component ("shift+enter"). */
  keys?: string;
  action: RowAction;
}

/** The keys that act on the selected row. `mod` is ⌘ on a Mac and Ctrl elsewhere. */
export type RowKey = 'enter' | 'shift+enter' | 'mod+enter' | 'mod+shift+c' | 'shift+space';

export interface Lineup {
  /** The rows to draw, in order. */
  rows: ComputedRef<SuggestionRow[]>;
  /** The selected row's index, or -1 with none. */
  selected: Readonly<Ref<number>>;
  selectedRow: ComputedRef<SuggestionRow | undefined>;
  /** How many rows are on screen: the arrows and the number keys stay among them. */
  shown: ComputedRef<number>;
  /** The last suggest reply shown, and the text that was in the box when it was. */
  reply: Readonly<ShallowRef<SuggestResponse | null>>;
  asked: Readonly<Ref<string>>;
  /** What a port's card asks while its quit waits for Enter. */
  confirmText: ComputedRef<string>;
  /** The action menu for the selected row, or for the typed text with none selected. */
  actions: ComputedRef<RowMenuItem[]>;

  /** A suggest reply arrived while `query` was in the box. */
  show(response: SuggestResponse, query: string): void;
  /** How many rows fit on screen. */
  fit(count: number): void;
  /** An arrow key. Pressed before any row exists, it moves once the rows arrive. */
  move(delta: number): void;
  /** The pointer moved onto a row. */
  hover(index: number): void;
  /** Selects a row, or none with -1, without it counting as the user's own move. */
  select(index: number): void;
  /** Makes a row wait for its second Enter. */
  arm(next: Armed): void;
  /** Stops waiting. Whether anything was. */
  disarm(): boolean;
  /** What a key would do now, or null when it does nothing here. */
  on(key: RowKey): RowAction | null;
}

/** What Rust sees: the text, behind its scope's bang when there is one. */
export function scopedText(scope: { bang: string } | null, query: string): string {
  return scope ? `!${scope.bang} ${query}` : query;
}

/** Rows from one source, and which of them takes Enter before the user moves. */
interface Block {
  rows: SuggestionRow[];
  preselect: number | null;
}

/** Puts a block in front of the list. A row it names takes Enter; when it names none, the
 *  list's own row keeps it, further down. */
function lead(list: Block, block: Block) {
  if (!block.rows.length) return;
  list.rows.unshift(...block.rows);
  list.preselect =
    block.preselect ?? (list.preselect === null ? null : list.preselect + block.rows.length);
}

// A pasted line that reads like a command gets a "Run in shell" row; Enter still goes to
// the web unless that row is picked.
const COMMAND_START =
  /^(?:git|gh|ls|ll|cd|cat|echo|grep|rg|find|curl|wget|npm|npx|bun|bunx|pnpm|yarn|node|deno|python3?|py|pip3?|uv|cargo|rustup|go|make|docker|kubectl|ssh|scp|rsync|brew|winget|choco|scoop|sudo|chmod|chown|mkdir|rm|mv|cp|touch|tail|head|ps|kill|df|du|code|wsl|pwsh|powershell|tar|unzip|ping|nslookup|ipconfig|ifconfig|[A-Z][a-z]+-[A-Z]\w+)$/;

function looksLikeCommand(text: string): boolean {
  const line = text.trim().replace(/^\$\s+/, '');
  if (!line || line.startsWith('!')) return false;
  if (/^(?:\.{1,2}|~)\//.test(line)) return true;
  const [first, ...rest] = line.split(/\s+/);
  return rest.length > 0 && (COMMAND_START.test(first) || /\s(?:\||&&)\s/.test(line));
}

const SHELL_ROW: SuggestionRow = {
  label: 'Run in shell',
  hint: '> or !sh',
  query: '',
  target: 'shell',
  kind: 'view',
  section: 'shell',
  icon: 'glyph:prompt',
};

function portName(use: PortUse): string {
  return use.name || `PID ${use.pid}`;
}

/** A copied calculation or conversion is kept, to show under the next one. */
function remembered(row: SuggestionRow): { question: string; answer: string } | undefined {
  const kept = ['glyph:calculator', 'glyph:conversion', 'glyph:history'];
  if (!row.subtitle || !kept.includes(row.icon ?? '')) return undefined;
  return { question: row.subtitle, answer: row.label };
}

/** Same keys in the same order: a tick that only rewrote a label. */
function sameKeys(previous: readonly string[], next: readonly string[]): boolean {
  if (previous.length !== next.length) return false;
  for (let i = 0; i < previous.length; i++) if (previous[i] !== next[i]) return false;
  return true;
}

/**
 * `lapsed` is called when a quit stops waiting because the selection left its row, so the bar
 * can take its prompt down.
 */
export function createLineup(src: LineupSources, lapsed?: () => void): Lineup {
  const reply = shallowRef<SuggestResponse | null>(null);
  const asked = ref('');
  const selected = ref(-1);
  const armed = shallowRef<Armed | null>(null);
  // Lists never scroll: only the rows that fit are shown (see v-fit).
  const fits = ref(Infinity);
  let userMoved = false;
  // Arrow presses that land before the first rows do.
  let pendingMove = 0;
  let shownKeys: string[] = [];

  /** The agenda for the typed text, and whether it leads the list. None until a feed is
   *  added, so `cal` and `calendar` stay ordinary searches. */
  function agendaFor(typed: string): (Block & { leads: boolean }) | null {
    const agenda = src.agenda();
    const day = calendarDay(typed);
    if (!day || !agenda?.feeds.length) return null;
    return { ...agendaRows(agenda, day, src.now()), leads: agendaLeads(typed) };
  }

  /** A meeting about to start, for the top of the empty bar. A link makes it take Enter. */
  function soonBlock(): Block {
    const events = src.agenda()?.events;
    const soon = events?.length ? soonRow(events, src.now()) : null;
    if (!soon) return { rows: [], preselect: null };
    return { rows: [soon], preselect: soon.calendar?.url ? 0 : null };
  }

  const built = computed<Block>(() => {
    const snapshot = src.snapshot();
    // A scope blanks the text the rows are built from.
    const typed = src.scope() ? '' : asked.value;
    const agenda = agendaFor(typed);
    if (agenda?.leads) return agenda;
    if (!reply.value) return agenda ?? { rows: [], preselect: null };
    const list = buildRows(reply.value, {
      snapshot,
      parkedName: src.parkedName(),
      typed,
      pastAnswers: src.pastAnswers(),
    });
    // A bare `cal` or `calendar` keeps Calculator or the Calendar app on top; the day follows.
    if (agenda) list.rows.push(...agenda.rows);
    const preview = src.power();
    const waiting = preview && armed.value?.kind === 'power' ? armed.value.key : '';
    lead(list, powerRows(snapshot?.power, preview, waiting, src.now));
    lead(list, timerRows(typed, snapshot?.timers ?? [], snapshot?.focus?.seconds, src.now));
    // Only a truly empty main bar grows a meeting row.
    if (!src.scope() && !typed.trim()) lead(list, soonBlock());
    if (looksLikeCommand(asked.value)) list.rows.push(SHELL_ROW);
    return list;
  });

  // Row keys read `rows`, so they have nothing to act on while something covers the list.
  const rows = computed(() => (src.covered() ? [] : built.value.rows));
  const selectedRow = computed(() =>
    selected.value >= 0 ? rows.value[selected.value] : undefined
  );
  const shown = computed(() => Math.min(rows.value.length, fits.value));

  // Calendar, timer and focus rows change with the clock and with fetches, after the search
  // that last set the selection. Follow the row, not the index. The same keys keep the
  // index, so a ticking label doesn't move the highlight. Once the user has moved, their
  // row stays selected, or nothing does if it left. Otherwise the list's preselect applies.
  watch(
    () => `${built.value.preselect ?? ''}|${built.value.rows.map(rowKey).join('\n')}`,
    () => {
      const next = built.value;
      const nextKeys = next.rows.map(rowKey);
      const index = selected.value;
      let kept: number;
      if (sameKeys(shownKeys, nextKeys)) {
        kept = index >= 0 && index < nextKeys.length ? index : -1;
      } else if (userMoved) {
        const key = index >= 0 ? shownKeys[index] : undefined;
        kept = key ? nextKeys.indexOf(key) : -1;
      } else {
        const preselect = next.preselect;
        kept = preselect !== null && preselect >= 0 && preselect < nextKeys.length ? preselect : -1;
      }
      shownKeys = nextKeys;
      selected.value = kept;
    },
    { flush: 'sync' }
  );

  // New text: a row stops waiting, and the next results choose the selection again. The
  // highlight stays put until they replace it, so it doesn't blink.
  watch(
    () => src.query(),
    () => {
      userMoved = false;
      armed.value = null;
    }
  );

  watch(
    () => src.scope(),
    () => {
      selected.value = -1;
      userMoved = false;
    }
  );

  watch(
    () => src.covered(),
    (covered) => {
      if (covered) pendingMove = 0;
    }
  );

  // A quit waiting for Enter belongs to the row it was asked on.
  watch(selected, () => {
    if (armed.value?.kind !== 'port') return;
    armed.value = null;
    lapsed?.();
  });

  function show(response: SuggestResponse, query: string) {
    reply.value = response;
    asked.value = query;
    if (pendingMove && rows.value.length > 0) {
      const delta = pendingMove;
      pendingMove = 0;
      move(delta);
    }
  }

  function fit(count: number) {
    fits.value = count;
  }

  function move(delta: number) {
    if (rows.value.length === 0) {
      pendingMove += delta;
      return;
    }
    userMoved = true;
    // Only rows that fit are shown, so moving never lands on one that isn't.
    const count = shown.value;
    if (count === 0) return;
    if (selected.value < 0) {
      selected.value = delta > 0 ? 0 : count - 1;
      return;
    }
    selected.value = (Math.min(selected.value, count - 1) + delta + count) % count;
  }

  function hover(index: number) {
    if (selected.value === index) return;
    userMoved = true;
    selected.value = index;
  }

  function select(index: number) {
    selected.value = index;
  }

  function arm(next: Armed) {
    armed.value = next;
  }

  function disarm(): boolean {
    const waiting = armed.value !== null;
    armed.value = null;
    return waiting;
  }

  /** The quit waiting for Enter on this port's process, if any. */
  function portArm(use: PortUse | undefined): 'quit' | 'force' | null {
    const waiting = armed.value;
    if (waiting?.kind !== 'port' || !use || use.pid !== waiting.pid) return null;
    return waiting.force ? 'force' : 'quit';
  }

  const confirmText = computed(() => {
    const use = selectedRow.value?.portUse;
    const waiting = portArm(use);
    if (!use || !waiting) return '';
    return `${waiting === 'force' ? 'Force quit' : 'Quit'} ${portName(use)}?`;
  });

  function typedText(): string {
    return scopedText(src.scope(), src.query());
  }

  function enter(): RowAction | null {
    const item = selectedRow.value;
    if (!item) return { do: 'run', text: typedText(), interpret: true };
    if (item.kind === 'answer') {
      return { do: 'copy', text: item.label, remember: remembered(item) };
    }
    if (item.portUse) {
      const waiting = portArm(item.portUse);
      const { pid } = item.portUse;
      if (!waiting) return { do: 'showProcess', pid };
      return { do: 'quitProcess', pid, name: portName(item.portUse), force: waiting === 'force' };
    }
    if (item.kind === 'netCard') {
      return item.target === 'ip'
        ? { do: 'copy', text: item.label }
        : { do: 'view', id: 'network' };
    }
    if (item.kind === 'calendar' || item.kind === 'calendarSoon') {
      const action = enterAction(item);
      if (action === 'join' && item.calendar?.url) {
        return { do: 'open', url: item.calendar.url, clears: 'text' };
      }
      if (action === 'copy' && item.calendar?.details) {
        return { do: 'copy', text: item.calendar.details };
      }
      return action === 'settings' ? { do: 'settings' } : null;
    }
    if (item.kind === 'timer' && item.timer) {
      const { seconds, label, focus } = item.timer;
      return { do: 'startTimer', seconds, label, focus: focus ?? false };
    }
    if (item.kind === 'timerPending' && item.timer?.id) {
      return { do: 'cancelTimer', id: item.timer.id, focus: item.timer.focus ?? false };
    }
    if (item.kind === 'powerPending' || (item.kind === 'power' && item.power?.cancel)) {
      return { do: 'cancelPower' };
    }
    if (item.kind === 'power' && item.power) {
      // Shut down, restart and sign out take a second Enter; sleep and lock go at once.
      const preview = item.power;
      const key = powerKey(preview);
      const waiting = armed.value?.kind === 'power' && armed.value.key === key;
      if (preview.confirm && !preview.at && !waiting) {
        return {
          do: 'arm',
          arm: { kind: 'power', key },
          notice: `Press Enter again to ${preview.label.toLowerCase()}, or Esc to back out`,
        };
      }
      return { do: 'power', preview };
    }
    if (item.kind === 'bookmark') return { do: 'open', url: item.query, clears: 'textAndNotice' };
    if (item.kind === 'note') return { do: 'note', id: item.noteId };
    if (item.kind === 'noteNew') return { do: 'newNote', text: item.query };
    if (item.kind === 'view') return { do: 'view', id: item.target };
    if (item.kind === 'query') {
      // Below a settings page, the web row is a plain search: picking it also teaches
      // Enter to search this text from now on.
      return { do: 'run', text: typedText(), interpret: rows.value[0]?.kind === 'query' };
    }
    if (item.kind === 'app' && item.appId) {
      return { do: 'launch', appId: item.appId, window: 'front' };
    }
    if (item.kind === 'window' && item.window) return { do: 'switch', handle: item.window };
    if (item.kind === 'setting' && item.settingId) return { do: 'setting', id: item.settingId };
    if (item.kind === 'file' && item.path) return { do: 'file', path: item.path };
    return { do: 'run', text: item.query, interpret: false };
  }

  /** Shift+Enter on a search opens it in Google's AI Mode (udm=50) instead of the usual
   *  results. Anything else ignores it. */
  function aiMode(): RowAction | null {
    const item = selectedRow.value;
    const searchRow = item && ['query', 'history', 'remote'].includes(item.kind) ? item : null;
    const text = (searchRow ? searchRow.query : src.query()).trim();
    const target = searchRow ? searchRow.target : reply.value?.target;
    if (!text || target !== 'web' || (item && !searchRow)) return null;
    return { do: 'open', url: `${googleUrl(text)}&udm=50`, clears: 'all' };
  }

  function on(key: RowKey): RowAction | null {
    const item = selectedRow.value;
    const file = item?.kind === 'file' ? item.path : undefined;
    switch (key) {
      case 'enter':
        return enter();
      case 'shift+enter':
        // On a browser, its private window (Incognito, InPrivate).
        if (item?.privateWindow && item.appId) {
          return { do: 'launch', appId: item.appId, window: 'private' };
        }
        return aiMode();
      case 'mod+enter':
        return file ? { do: 'reveal', path: file } : null;
      case 'mod+shift+c':
        return file ? { do: 'copyPath', path: file } : null;
      case 'shift+space':
        return item?.kind === 'file' ? { do: 'preview' } : null;
    }
  }

  /** Port rows: Enter shows the process in Resources; the menu quits it (a second Enter
   *  confirms, as in Resources), copies its PID or opens its local page. */
  function portActions(use: PortUse, card: boolean): RowMenuItem[] {
    const name = portName(use);
    const quit = (force: boolean): RowAction => ({
      do: 'arm',
      arm: { kind: 'port', pid: use.pid, force },
      // The card says so itself; a plain row needs the line.
      notice: card
        ? null
        : `Press Enter to ${force ? 'force quit' : 'quit'} ${name}, or Esc to back out`,
    });
    const list: RowMenuItem[] = [
      { label: 'Show in Resources', keys: 'enter', action: { do: 'showProcess', pid: use.pid } },
      { label: `Quit ${name}`, action: quit(false) },
      { label: `Force quit ${name}`, action: quit(true) },
      { label: 'Copy process ID', action: { do: 'copy', text: String(use.pid) } },
    ];
    if (use.protocol === 'TCP' && use.state === 'LISTEN') {
      const url = `http://localhost:${use.port}`;
      list.push({ label: `Open ${url}`, action: { do: 'open', url, clears: 'all' } });
    }
    if (use.command) {
      list.push({ label: 'Copy command', action: { do: 'copy', text: use.command } });
    }
    return list;
  }

  function rowActions(item: SuggestionRow | undefined): RowMenuItem[] {
    const list: RowMenuItem[] = [];
    if (item?.portUse) {
      list.push(...portActions(item.portUse, item.kind === 'portCard'));
    } else if (item?.kind === 'answer') {
      list.push({
        label: 'Copy answer',
        action: { do: 'copy', text: item.label, remember: remembered(item) },
      });
    } else if (item?.kind === 'netCard') {
      if (item.target === 'ip') {
        list.push({
          label: `Copy ${item.label}`,
          keys: 'enter',
          action: { do: 'copy', text: item.label },
        });
      }
      list.push({ label: 'Open Network', action: { do: 'view', id: 'network' } });
      list.push({ label: 'Run speed test', action: { do: 'view', id: 'speedtest' } });
    } else if (item?.kind === 'app' && item.appId && item.windows?.length) {
      // A running app: switch to any of its windows, start another, or close it.
      const appId = item.appId;
      for (const open of item.windows.slice(0, 5)) {
        list.push({
          label: `Switch to ${open.title}`,
          action: { do: 'switch', handle: open.handle },
        });
      }
      list.push({ label: 'Open a new window', action: { do: 'launch', appId, window: 'new' } });
      if (item.privateWindow) {
        list.push({
          label: `Open ${item.privateWindow} window`,
          keys: 'shift+enter',
          action: { do: 'launch', appId, window: 'private' },
        });
      }
      list.push({
        label: 'Close window',
        action: { do: 'closeWindow', handle: item.windows[0].handle },
      });
      list.push({
        label: `Quit ${item.label}`,
        action: { do: 'quitApp', appId, name: item.label },
      });
    } else if (item?.kind === 'app' && item.appId) {
      const appId = item.appId;
      list.push({ label: `Open ${item.label}`, action: { do: 'launch', appId, window: 'front' } });
      if (item.privateWindow) {
        list.push({
          label: `Open ${item.privateWindow} window`,
          keys: 'shift+enter',
          action: { do: 'launch', appId, window: 'private' },
        });
      }
      if (item.running) {
        list.push({
          label: `Quit ${item.label}`,
          action: { do: 'quitApp', appId, name: item.label },
        });
      }
      list.push({ label: 'Copy name', action: { do: 'copy', text: item.label } });
    } else if (item?.kind === 'window' && item.window) {
      const handle = item.window;
      list.push({ label: 'Switch', action: { do: 'switch', handle } });
      list.push({ label: 'Close window', action: { do: 'closeWindow', handle } });
      if (item.appId) {
        list.push({
          label: `Quit ${item.hint}`,
          action: { do: 'quitApp', appId: item.appId, name: item.hint },
        });
      }
    } else if (item?.kind === 'calendar' || item?.kind === 'calendarSoon') {
      const cal = item.calendar;
      if (cal?.url) {
        list.push({
          label: 'Join',
          keys: 'enter',
          action: { do: 'open', url: cal.url, clears: 'nothing' },
        });
        list.push({ label: 'Copy link', action: { do: 'copy', text: cal.url } });
      }
      if (cal?.details) {
        list.push({ label: 'Copy details', action: { do: 'copy', text: cal.details } });
      }
    } else if (item?.kind === 'file' && item.path) {
      const path = item.path;
      list.push({ label: `Open ${item.label}`, action: { do: 'file', path } });
      list.push({
        label: isMac ? 'Quick Look' : src.previewing() ? 'Close preview' : 'Preview',
        action: { do: 'preview' },
      });
      list.push({
        label: `Show in ${isMac ? 'Finder' : 'Explorer'}`,
        action: { do: 'reveal', path },
      });
      list.push({ label: 'Copy path', action: { do: 'copy', text: path } });
    } else if (item?.kind === 'setting' && item.settingId) {
      list.push({ label: `Open ${item.label}`, action: { do: 'setting', id: item.settingId } });
    } else {
      const text = item ? item.query : src.query().trim();
      if (!text) return list;
      const link = (item ? item.target : reply.value?.target) === 'url';
      list.push({
        label: link ? 'Open link' : 'Search Google',
        action: { do: 'run', text, interpret: false },
      });
      list.push({
        label: 'Copy link',
        action: { do: 'copy', text: link ? text : googleUrl(text) },
      });
      list.push({ label: 'Copy text', action: { do: 'copy', text } });
    }
    return list;
  }

  // Anything that can have a hotkey or alias gets one more action, which opens Settings on it.
  const actions = computed<RowMenuItem[]>(() => {
    const item = selectedRow.value;
    const list = rowActions(item);
    const bindable = item ? bindingTarget(item) : null;
    if (!bindable) return list;
    const set = src.snapshot()?.bindings?.find((binding) => binding.target === bindable.target);
    const label = set ? 'Change hotkey or alias…' : 'Set hotkey or alias…';
    return [...list, { label, action: { do: 'bind', ...bindable } }];
  });

  return {
    rows,
    selected,
    selectedRow,
    shown,
    reply,
    asked,
    confirmText,
    actions,
    show,
    fit,
    move,
    hover,
    select,
    arm,
    disarm,
    on,
  };
}

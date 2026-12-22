<script setup lang="ts">
  import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue';
  import RowIcon from './RowIcon.vue';
  import { GLYPHS } from './glyphs';
  import { vTip } from '../tip';
  import { bytes, elapsed } from '../format';
  import { gpuTitle } from './footerStats';
  import { isMac } from '../keys';
  import { useLater, usePoll } from '../poll';
  import KeyHints from '../components/KeyHints.vue';
  import BackButton from './BackButton.vue';
  import ActionMenu from '../components/ActionMenu.vue';
  import { MENU_HINTS, isMenuKey, useActionMenu, type MenuAction } from '../components/actionMenu';
  import ResourceDetailPane from './ResourceDetail.vue';
  import { AppTrends, type Reading } from './resourceHistory';
  import ResourceSpark from './ResourceSpark.vue';
  import { GRADE_NAMES, useNetworkSummary } from './network';
  import ResourceDrill from './ResourceDrill.vue';
  import {
    errorMessage,
    resourcesClosed,
    resourcesCores,
    resourcesDetail,
    resourcesMemory,
    resourcesProcesses,
    resourcesQuit,
    resourcesRelaunch,
    resourcesReveal,
    resourcesSnapshot,
    resourcesSwitch,
  } from '../api';
  import type {
    Battery,
    CoreHeat,
    MemoryBreakdown,
    ResourceDetail,
    ResourceProcess,
    ResourcePoint,
    ResourceRow,
    ResourceSnapshot,
    ResourceSort,
  } from '../types';

  // System Resources: the machine's CPU, memory, GPU and network over the last 15 minutes, and the
  // apps using them, live. Rows are apps (helpers counted in) or command-line programs; Enter
  // switches to one, Delete (⌘⌫) force quits it, after an inline confirm: the app goes at once,
  // helpers, tray icon and all. Explorer (Finder, the Dock) is restarted instead; Shift+Delete
  // (⌥⌘⌫) force quits that too.
  const emit = defineEmits<{ exit: []; search: [text: string]; network: [] }>();
  /** Text to filter by on opening (a process ID, from a port's row). */
  const props = defineProps<{ initialFilter?: string }>();

  const SORTS: { id: ResourceSort; label: string }[] = [
    { id: 'cpu', label: 'CPU' },
    { id: 'memory', label: 'Memory' },
    // The third column: per-process GPU on Windows, which counts it; disk I/O on macOS,
    // where per-process GPU needs root.
    isMac ? { id: 'disk', label: 'Disk' } : { id: 'gpu', label: 'GPU' },
    { id: 'name', label: 'Name' },
  ];
  const COLUMNS = [SORTS[3], SORTS[0], SORTS[1], SORTS[2]];
  /** After a key or the pointer moves the selection, the order holds this long. */
  const HOLD_MS = 2000;
  /** The order changes at most this often, by values smoothed over about this many seconds. */
  const ORDER_MS = 3000;
  const SMOOTH_S = 4;
  /** Every row, for the scrolling list. */
  const ROWS_WANTED = 500;
  const LIST_HINTS = [
    { keys: 'enter', label: 'switch' },
    { keys: isMac ? 'mod+backspace' : 'delete', label: 'force quit' },
    { keys: 'shift+space', label: 'info' },
    { keys: 'tab', label: 'sort' },
    { keys: 'mod+k', label: 'actions' },
  ];
  const CONFIRM_HINTS = [
    { keys: 'enter', label: 'yes' },
    { keys: 'esc', label: 'no' },
  ];
  const finder = isMac ? 'Finder' : 'Explorer';

  const inputEl = ref<HTMLInputElement | null>(null);
  const filter = ref(props.initialFilter ?? '');
  const sort = ref<ResourceSort>('cpu');
  // Replaced whole each tick, never edited, so it needs no deep tracking.
  const data = shallowRef<ResourceSnapshot | null>(null);
  const rows = ref<ResourceRow[]>([]);
  const selectedKey = ref('');
  const notice = ref<string | null>(null);
  /** The quit waiting for a second press, on the selected row. */
  const confirming = ref<{ key: string; force: boolean } | null>(null);
  const menu = useActionMenu(() => actions.value);
  const { open: actionsOpen, index: actionIndex } = menu;
  /** The inspector sits beside the list. A system metric takes its place. */
  const detailOpen = ref(false);
  const detail = ref<ResourceDetail | null>(null);
  type Drill = 'cpu' | 'memory' | 'gpu';
  const drill = ref<Drill | null>(null);
  const heat = ref<CoreHeat | null>(null);
  const memoryParts = ref<MemoryBreakdown | null>(null);
  const live = ref(false);

  /** How long the last tick took, start to finish, for the footer's tooltip. */
  const tickMs = ref(0);

  let generation = 0;
  let heldUntil = 0;
  /** When the order last changed, and each row's smoothed value (see `apply`). */
  let rankedAt = 0;
  let smoothedAt = 0;
  const smoothed = new Map<string, number>();
  const pointerIn = ref(false);
  const later = useLater();
  const poll = usePoll(tick, 1000, live);
  const connection = useNetworkSummary(live);
  const trends = new AppTrends();
  const sampledAt = ref(0);
  const inspecting = computed(() => detailOpen.value && !!current.value && !actionsOpen.value);
  const trendMetric = computed(() => (sort.value === 'memory' ? 'memory' : 'cpu'));
  const trendSeries = computed(() => {
    const metric = trendMetric.value;
    const series = new Map<string, Reading[]>();
    let peak = metric === 'cpu' ? 10 : 1;
    for (const row of rows.value) {
      if (!row.windowed || row[metric] === null) continue;
      const points = trends.readings(row.key, metric, sampledAt.value);
      for (const point of points) peak = Math.max(peak, point.value);
      series.set(row.key, points);
    }
    return { series, ceiling: peak * 1.1 };
  });

  // The list as drawn: "Apps" and "Background processes" headers that fold their rows away
  // (remembered), and under an expanded row, the processes it's made of.
  type Group = 'apps' | 'background';
  type Entry =
    | { kind: 'group'; key: string; group: Group; count: number }
    | { kind: 'row'; key: string; row: ResourceRow; index: number }
    | { kind: 'process'; key: string; process: ResourceProcess };
  const GROUP_NAMES: Record<Group, string> = { apps: 'Apps', background: 'Background processes' };
  const COLLAPSED_KEY = 'zephyr.resources.collapsed';
  const collapsed = ref(savedCollapsed());
  /** Rows showing their processes, and those processes as of the last tick. */
  const expanded = ref(new Set<string>());
  const children = shallowRef(new Map<string, ResourceProcess[]>());

  function groupOf(row: ResourceRow): Group {
    return row.windowed ? 'apps' : 'background';
  }

  function savedCollapsed(): Set<Group> {
    try {
      const saved = JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? '[]');
      return new Set((Array.isArray(saved) ? saved : []).filter((g) => g in GROUP_NAMES));
    } catch {
      return new Set();
    }
  }

  function toggleGroup(group: Group) {
    const next = new Set(collapsed.value);
    if (!next.delete(group)) next.add(group);
    collapsed.value = next;
    try {
      localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...next]));
    } catch {
      // Not remembered, then.
    }
  }

  /** "Apps" above the first app row and "Background" above the first other one, when both. */
  const entries = computed<Entry[]>(() => {
    const counts = { apps: 0, background: 0 };
    for (const row of rows.value) counts[groupOf(row)]++;
    // Headers only when there's something to tell apart.
    const grouped = counts.apps > 0 && counts.background > 0;
    const list: Entry[] = [];
    let last: Group | null = null;
    let index = 0;
    for (const row of rows.value) {
      const group = groupOf(row);
      if (grouped && group !== last) {
        list.push({ kind: 'group', key: `group:${group}`, group, count: counts[group] });
        last = group;
      }
      if (grouped && collapsed.value.has(group)) continue;
      list.push({ kind: 'row', key: row.key, row, index: index++ });
      if (!expanded.value.has(row.key)) continue;
      for (const process of children.value.get(row.key) ?? []) {
        list.push({ kind: 'process', key: `${row.key}#${process.pid}`, process });
      }
    }
    return list;
  });
  /** The rows the keys move through: those not folded away. */
  const visible = computed(() => entries.value.flatMap((e) => (e.kind === 'row' ? [e.row] : [])));

  const selectedIndex = computed(() => {
    const index = visible.value.findIndex((row) => row.key === selectedKey.value);
    return index < 0 ? 0 : index;
  });
  const current = computed<ResourceRow | undefined>(() => visible.value[selectedIndex.value]);
  // A confirm belongs to its row: folding, filtering or a refresh that moves the selection
  // off it drops it, so Enter can never end some other app.
  watch(
    () => current.value?.key,
    (key) => {
      if (confirming.value && confirming.value.key !== key) confirming.value = null;
    }
  );

  function toggleExpand(row: ResourceRow) {
    const next = new Set(expanded.value);
    if (!next.delete(row.key)) next.add(row.key);
    expanded.value = next;
    void loadChildren();
  }

  /** Reads the processes of each expanded row that shows. */
  async function loadChildren() {
    const open = visible.value.filter((row) => expanded.value.has(row.key) && row.pids.length > 1);
    if (open.length === 0) {
      if (children.value.size) children.value = new Map();
      return;
    }
    const lists = await Promise.all(
      open.map((row) => resourcesProcesses(row.pids).catch(() => [] as ResourceProcess[]))
    );
    children.value = new Map(open.map((row, index) => [row.key, lists[index]]));
  }

  onMounted(async () => {
    start();
    await nextTick();
    inputEl.value?.focus();
  });

  onUnmounted(stop);

  // The inspector stays beside the list, following both arrow keys and clicks.
  let detailRequest = 0;
  async function refreshDetail() {
    const row = current.value;
    const ticket = ++detailRequest;
    if (!row || !detailOpen.value || !live.value) return;
    const next = await resourcesDetail(row.key, row.pids).catch(() => null);
    if (ticket === detailRequest && current.value?.key === row.key) detail.value = next;
  }

  watch([() => current.value?.key, detailOpen], () => {
    detail.value = null;
    void refreshDetail();
  });

  watch([filter, sort], () => {
    heldUntil = 0;
    rankedAt = 0;
    smoothedAt = 0;
    smoothed.clear();
    confirming.value = null;
    void tick();
  });

  /** Ticks while the bar shows; the bar stops it when it hides. */
  function start() {
    if (live.value) poll.restart();
    else live.value = true;
  }

  /** The backend lets the process table go once nothing has asked for it in a while. */
  function stop() {
    live.value = false;
    void resourcesClosed().catch(() => undefined);
  }

  // Keep the selection in sight as the keys move it or the list changes height.
  watch([selectedIndex, inspecting, drill, actionsOpen], async ([index]) => {
    await nextTick();
    document.getElementById(`res-row-${index}`)?.scrollIntoView({ block: 'nearest' });
  });

  async function tick() {
    const ticket = ++generation;
    try {
      const started = performance.now();
      const next = await resourcesSnapshot(sort.value, filter.value, ROWS_WANTED);
      if (ticket !== generation) return;
      sampledAt.value = Date.now() / 1000;
      trends.record(next.rows, sampledAt.value);
      const previous = current.value?.key;
      data.value = next;
      if (drill.value === 'gpu' && !next.totals.gpu) drill.value = null;
      apply(next.rows);
      // A changed selection already loads the details through the watcher.
      if (inspecting.value && current.value?.key === previous) await refreshDetail();
      await loadChildren();
      if (drill.value === 'cpu') heat.value = await resourcesCores().catch(() => null);
      if (drill.value === 'memory') {
        memoryParts.value = await resourcesMemory().catch(() => null);
      }
      tickMs.value = Math.round(performance.now() - started);
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  /** The value the list sorts by, or null for Name (and when it can't be read). */
  function metric(row: ResourceRow): number | null {
    switch (sort.value) {
      case 'memory':
        return row.memory;
      case 'disk':
        return row.disk;
      case 'gpu':
        return row.gpu ?? null;
      case 'name':
        return null;
      default:
        return row.cpu;
    }
  }

  /** Eases each row's value toward its new reading, so a one-tick spike doesn't reorder. */
  function smooth(next: ResourceRow[]) {
    const now = Date.now();
    const weight = smoothedAt ? 1 - Math.exp(-(now - smoothedAt) / 1000 / SMOOTH_S) : 1;
    smoothedAt = now;
    const before = new Map(smoothed);
    smoothed.clear();
    for (const row of next) {
      const value = metric(row);
      if (value === null) continue;
      const last = before.get(row.key);
      smoothed.set(row.key, last === undefined ? value : last + (value - last) * weight);
    }
  }

  /** Apps first, then background processes; each by name or by its smoothed value. */
  function ranked(next: ResourceRow[]): ResourceRow[] {
    const byName = (a: ResourceRow, b: ResourceRow) =>
      a.label.toLowerCase().localeCompare(b.label.toLowerCase());
    return [...next].sort((a, b) => {
      if (a.windowed !== b.windowed) return a.windowed ? -1 : 1;
      if (sort.value === 'name') return byName(a, b);
      const left = smoothed.get(a.key);
      const right = smoothed.get(b.key);
      if (left === undefined || right === undefined) {
        return left === right ? byName(a, b) : left === undefined ? 1 : -1;
      }
      return right - left || byName(a, b);
    });
  }

  // The order changes every few seconds at most, by values smoothed over a few seconds. In
  // between, and while the pointer is over the list or the keys are moving through it, rows
  // keep their places (new ones join the end of their group) so nothing slides away.
  function apply(next: ResourceRow[]) {
    smooth(next);
    const now = Date.now();
    const holding =
      (now < heldUntil || confirming.value !== null || pointerIn.value) && rows.value.length > 0;
    if (!holding && now - rankedAt >= ORDER_MS) {
      next = ranked(next);
      rankedAt = now;
    } else {
      const place = new Map(rows.value.map((row, index) => [row.key, index]));
      const arrival = new Map(next.map((row, index) => [row.key, rows.value.length + index]));
      const at = (row: ResourceRow) => place.get(row.key) ?? arrival.get(row.key) ?? 0;
      next = [...next].sort((a, b) =>
        a.windowed !== b.windowed ? (a.windowed ? -1 : 1) : at(a) - at(b)
      );
    }
    rows.value = next;
    if (!next.some((row) => row.key === selectedKey.value)) {
      selectedKey.value = next[0]?.key ?? '';
      confirming.value = null;
    }
  }

  function select(index: number) {
    const row = visible.value[index];
    if (!row) return;
    heldUntil = Date.now() + HOLD_MS;
    if (row.key !== selectedKey.value) confirming.value = null;
    selectedKey.value = row.key;
  }

  function move(delta: number) {
    const count = visible.value.length;
    if (count === 0) return;
    select((Math.min(selectedIndex.value, count - 1) + delta + count) % count);
  }

  function setSort(next: ResourceSort) {
    sort.value = next;
  }

  function cycleSort(backward: boolean) {
    const index = SORTS.findIndex((item) => item.id === sort.value);
    sort.value = SORTS[(index + (backward ? -1 : 1) + SORTS.length) % SORTS.length].id;
  }

  async function switchTo(row = current.value) {
    if (!row) return;
    try {
      // A process with no window shows its info instead.
      if (!(await resourcesSwitch(row.pids))) openDetail();
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  /** First press asks on the row; the second (or Enter) does it. Only Explorer (Finder, the
   *  Dock) has a gentler choice, a restart; everything else is force quit. */
  function askQuit(force: boolean) {
    const row = current.value;
    if (!row) return;
    force ||= !row.relaunch;
    if (force && row.protected) {
      notice.value = `${row.label} keeps the system running, so it can't be force quit.`;
      return;
    }
    const same = confirming.value?.key === row.key && confirming.value.force === force;
    if (same) void quit(row, force);
    else confirming.value = { key: row.key, force };
  }

  async function quit(row: ResourceRow, force: boolean) {
    confirming.value = null;
    actionsOpen.value = false;
    force ||= !row.relaunch;
    try {
      if (!force) {
        await resourcesRelaunch(row.name, row.pids);
        notice.value = `Relaunched ${row.label}.`;
      } else {
        const ended = await resourcesQuit(row.name, row.pids, true);
        notice.value = `Force quit ${row.label}${ended > 1 ? ` (${ended} processes)` : ''}.`;
      }
      heldUntil = 0;
      later(tick, 400);
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  async function reveal() {
    const row = current.value;
    if (!row?.path) return;
    try {
      await resourcesReveal(row.path);
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  /** The list leaves command lines out, so this asks for the row's. */
  async function copyCommand(row: ResourceRow) {
    const found =
      detail.value?.key === row.key ? detail.value : await resourcesDetail(row.key, row.pids);
    if (found?.command) await copy(found.command, 'command');
    else notice.value = `${row.label}'s command line needs administrator rights to read.`;
  }

  async function copy(text: string, what: string) {
    try {
      await navigator.clipboard.writeText(text);
      notice.value = `Copied the ${what}.`;
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  const QUIT_KEYS = isMac ? 'mod+backspace' : 'delete';
  const FORCE_KEYS = isMac ? 'mod+alt+backspace' : 'shift+delete';
  /** Finder and the Dock come back by themselves on a Mac; Explorer is restarted. */
  const RELAUNCH = isMac ? 'Relaunch' : 'Restart';

  const actions = computed<MenuAction[]>(() => {
    const row = current.value;
    if (!row) return [];
    const noPath = row.locked ? 'Needs administrator rights' : 'Not known';
    return [
      { label: `Switch to ${row.label}`, keys: 'enter', run: () => switchTo(row) },
      {
        label: detailOpen.value ? 'Hide info' : 'Show info',
        keys: 'shift+space',
        run: toggleDetail,
      },
      ...(row.relaunch
        ? [{ label: `${RELAUNCH} ${row.label}`, keys: QUIT_KEYS, run: () => quit(row, false) }]
        : []),
      {
        label: `Force quit ${row.label}`,
        keys: row.relaunch ? FORCE_KEYS : QUIT_KEYS,
        disabled: row.protected ? 'Keeps the system running' : undefined,
        run: () => quit(row, true),
      },
      {
        label: `Show in ${finder}`,
        disabled: row.path ? undefined : noPath,
        run: () => reveal(),
      },
      { label: `Search the web for ${row.label}`, run: () => emit('search', row.label) },
      {
        label: row.pids.length > 1 ? 'Copy process IDs' : 'Copy process ID',
        run: () => copy(row.pids.join(' '), row.pids.length > 1 ? 'process IDs' : 'process ID'),
      },
      {
        label: 'Copy path',
        disabled: row.path ? undefined : noPath,
        run: () => copy(row.path, 'path'),
      },
      {
        label: 'Copy command',
        disabled: row.locked ? noPath : undefined,
        run: () => copyCommand(row),
      },
    ];
  });

  function openDetail() {
    if (!current.value) return;
    drill.value = null;
    detailOpen.value = true;
  }

  function toggleDetail() {
    if (detailOpen.value) detailOpen.value = false;
    else openDetail();
  }

  function toggleDrill(kind: Drill) {
    confirming.value = null;
    detailOpen.value = false;
    drill.value = drill.value === kind ? null : kind;
    if (drill.value && drill.value !== 'gpu') void tick();
  }

  /** Called by the bar for every key while System Resources is showing. */
  function onKey(event: KeyboardEvent) {
    const modifier = event.metaKey || event.ctrlKey;
    // Return to the list before acting on a process.
    if (
      drill.value &&
      !actionsOpen.value &&
      (event.key.length === 1 ||
        ['Escape', 'Backspace', 'Delete', 'Enter', 'ArrowUp', 'ArrowDown', 'Tab'].includes(
          event.key
        ))
    ) {
      drill.value = null;
      if (['Escape', 'Backspace', 'Delete', 'Enter'].includes(event.key)) {
        event.preventDefault();
        return;
      }
    }
    // Opening the menu backs out of a quit waiting for its second press.
    if (isMenuKey(event)) confirming.value = null;
    if (menu.onKey(event)) return;
    if (modifier && event.key === 'Backspace' && isMac) {
      event.preventDefault();
      if (!event.repeat) askQuit(event.altKey);
      return;
    }
    // Windows: Delete ends the task, as in Task Manager, unless it would delete typed text.
    const input = inputEl.value;
    const caretAtEnd = !input || input.selectionStart === filter.value.length;
    if (!isMac && event.key === 'Delete' && !modifier && caretAtEnd) {
      event.preventDefault();
      if (!event.repeat) askQuit(event.shiftKey);
      return;
    }
    if (event.key === ' ' && event.shiftKey && !modifier && !event.altKey) {
      event.preventDefault();
      if (event.repeat) return;
      toggleDetail();
      return;
    }
    if (confirming.value) {
      const pending = confirming.value;
      if (event.key === 'Enter') {
        event.preventDefault();
        const row = current.value;
        if (row?.key === pending.key && !event.repeat) void quit(row, pending.force);
        return;
      }
      confirming.value = null;
      if (event.key === 'Escape') {
        event.preventDefault();
        return;
      }
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      if (detailOpen.value) detailOpen.value = false;
      else if (notice.value) notice.value = null;
      else if (filter.value) filter.value = '';
      else emit('exit');
      return;
    }
    if (event.key === 'Backspace' && !event.repeat && filter.value === '') {
      event.preventDefault();
      emit('exit');
      return;
    }
    if (event.key === 'Tab') {
      event.preventDefault();
      cycleSort(event.shiftKey);
      return;
    }
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      move(event.key === 'ArrowDown' ? 1 : -1);
      return;
    }
    // → opens a row's processes and ← closes them, unless the caret has text to move over.
    const row = current.value;
    if (event.key === 'ArrowRight' && !modifier && caretAtEnd && row && row.pids.length > 1) {
      event.preventDefault();
      if (!expanded.value.has(row.key)) toggleExpand(row);
      return;
    }
    if (event.key === 'ArrowLeft' && !modifier && row && expanded.value.has(row.key)) {
      if (input && input.selectionStart !== 0) return;
      event.preventDefault();
      toggleExpand(row);
      return;
    }
    if (event.key === 'Enter') {
      event.preventDefault();
      if (!event.repeat) void switchTo();
    }
  }

  /** "54 °C": hardware temperatures are always Celsius, whatever unit the weather uses. */
  function degrees(value: number | null | undefined): string {
    return value == null ? '' : `${Math.round(value)} °C`;
  }

  function percent(value: number): string {
    return value < 10 ? `${value.toFixed(1)}%` : `${Math.round(value)}%`;
  }

  /** "84%, 3:12 left", "Charging 61%", "Full". */
  function batteryText(battery: Battery): string {
    const percentText = `${Math.round(battery.percent)}%`;
    const left = battery.secondsLeft
      ? `${Math.floor(battery.secondsLeft / 3600)}:${String(Math.floor((battery.secondsLeft % 3600) / 60)).padStart(2, '0')}`
      : '';
    if (battery.state === 'full') return `Battery full`;
    if (battery.state === 'charging') {
      return `Charging ${percentText}${left ? `, ${left} to full` : ''}`;
    }
    return `Battery ${percentText}${left ? `, ${left} left` : ''}`;
  }

  function uptime(seconds: number): string {
    const days = Math.floor(seconds / 86400);
    const hours = Math.floor((seconds % 86400) / 3600);
    const minutes = Math.floor((seconds % 3600) / 60);
    if (days) return `${days}d ${hours}h`;
    if (hours) return `${hours}h ${minutes}m`;
    return `${minutes}m`;
  }

  const tiles = computed(() => {
    const snapshot = data.value;
    if (!snapshot) return null;
    const series = (read: (point: ResourcePoint) => number) =>
      snapshot.history.map((point) => ({ age: point.age, value: read(point) }));
    const traffic = (point: ResourcePoint) => point.down + point.up;
    const totals = snapshot.totals;
    const net = connection.value;
    const grade =
      net?.watching && (net.offline || net.median !== null)
        ? net.offline
          ? 'poor'
          : net.grade
        : null;
    return {
      cpu: {
        value: percent(totals.cpu),
        temp: degrees(totals.cpuTemp),
        points: series((p) => p.cpu),
      },
      memory: {
        value: bytes(totals.memoryUsed).split(' '),
        total: bytes(totals.memoryTotal, 0),
        share: totals.memoryTotal
          ? Math.round((100 * totals.memoryUsed) / totals.memoryTotal) + '%'
          : '',
        points: series((p) => p.memory),
      },
      gpu: totals.gpu
        ? {
            value: percent(totals.gpu.usage),
            memory: totals.gpu.memoryUsed ? bytes(totals.gpu.memoryUsed) : '',
            title: gpuTitle(
              totals.gpu.name,
              totals.gpu.usage,
              totals.gpu.memoryUsed,
              totals.gpu.memoryTotal
            ),
            points: series((p) => p.gpu),
            ceiling: Math.ceil(Math.max(10, ...snapshot.history.map((p) => p.gpu)) / 10) * 10,
            temp: degrees(totals.gpuTemp),
          }
        : null,
      network: {
        down: bytes(totals.netDown).split(' '),
        up: bytes(totals.netUp).split(' '),
        grade,
        label: grade ? (net?.offline ? 'Offline' : GRADE_NAMES[grade]) : '',
        points: series(traffic),
      },
    };
  });

  /** A child process's CPU bar is one core on macOS or the whole machine on Windows. */
  function cpuWidth(row: { cpu: number | null }): string {
    return `${Math.min(100, Math.max(0, row.cpu ?? 0))}%`;
  }

  defineExpose({ onKey, start, stop });
</script>

<template>
  <div class="resources" :class="{ inspecting, 'by-memory': sort === 'memory' }">
    <div class="input-row">
      <BackButton @back="emit('exit')" />
      <strong>Resources</strong>
      <svg class="res-search" viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.search" />
      <input
        ref="inputEl"
        v-model="filter"
        class="query"
        type="text"
        role="combobox"
        aria-label="Filter apps and processes"
        aria-autocomplete="list"
        :aria-controls="actionsOpen ? 'res-actions' : 'res-list'"
        :aria-expanded="actionsOpen || rows.length > 0"
        :aria-activedescendant="
          actionsOpen
            ? `res-actions-${actionIndex}`
            : visible.length && !drill
              ? `res-row-${selectedIndex}`
              : undefined
        "
        placeholder="Filter apps and processes"
        spellcheck="false"
        autocomplete="off"
        autocapitalize="off"
      />
      <button
        v-if="current && !drill && !actionsOpen"
        type="button"
        class="chip res-info"
        :aria-pressed="detailOpen"
        v-tip="'Inspect selected process (Shift + Space)'"
        @mousedown.prevent
        @click="toggleDetail"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <rect x="3" y="4" width="18" height="16" rx="3" />
          <path d="M14 4v16" />
        </svg>
        Info
      </button>
    </div>

    <div v-if="tiles" class="res-tiles">
      <button
        type="button"
        class="res-tile tile-cpu"
        :class="{ active: drill === 'cpu' }"
        v-tip="drill === 'cpu' ? 'Back to the list (Esc)' : 'Each processor'"
        @mousedown.prevent
        @click="toggleDrill('cpu')"
      >
        <span class="res-tile-head">
          <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.cpu" />
          CPU
          <span
            v-if="tiles.cpu.temp"
            :class="{ hot: (data?.totals.cpuTemp ?? 0) >= 100 }"
            class="res-temp"
            v-tip="'CPU temperature'"
            >{{ tiles.cpu.temp }}</span
          >
        </span>
        <span class="res-tile-value">{{ tiles.cpu.value }}</span>
        <ResourceSpark :points="tiles.cpu.points" />
      </button>
      <button
        type="button"
        class="res-tile tile-memory"
        :class="{ active: drill === 'memory' }"
        v-tip="drill === 'memory' ? 'Back to the list (Esc)' : 'Where the memory is'"
        @mousedown.prevent
        @click="toggleDrill('memory')"
      >
        <span class="res-tile-head">
          <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.memory" />
          Memory <span class="res-temp">{{ tiles.memory.share }}</span>
        </span>
        <span class="res-tile-value"
          >{{ tiles.memory.value[0] }} <span class="res-unit">{{ tiles.memory.value[1] }}</span>
          <small>of {{ tiles.memory.total }}</small></span
        >
        <ResourceSpark :points="tiles.memory.points" :ceiling="1" />
      </button>
      <button
        type="button"
        v-if="tiles.gpu"
        class="res-tile tile-gpu"
        :class="{ active: drill === 'gpu' }"
        v-tip="drill === 'gpu' ? 'Back to the list (Esc)' : tiles.gpu.title"
        @mousedown.prevent
        @click="toggleDrill('gpu')"
      >
        <span class="res-tile-head">
          <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.gpu" />
          GPU
          <span
            v-if="tiles.gpu.temp"
            :class="{ hot: (data?.totals.gpuTemp ?? 0) >= 100 }"
            class="res-temp"
            v-tip="'GPU temperature'"
            >{{ tiles.gpu.temp }}</span
          >
        </span>
        <span class="res-tile-value"
          >{{ tiles.gpu.value }}
          <small v-if="tiles.gpu.memory">· {{ tiles.gpu.memory }}</small></span
        >
        <ResourceSpark :points="tiles.gpu.points" />
      </button>
      <button
        type="button"
        class="res-tile tile-network"
        v-tip="'Open Network'"
        @mousedown.prevent
        @click="emit('network')"
      >
        <span class="res-tile-head">
          <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.updown" />
          <span>Network</span>
          <span class="res-temp" :class="tiles.network.grade">{{ tiles.network.label }}</span>
        </span>
        <span class="res-rates">
          <span
            >↓ {{ tiles.network.down[0] }} <small>{{ tiles.network.down[1] }}/s</small></span
          >
          <span
            >↑ {{ tiles.network.up[0] }} <small>{{ tiles.network.up[1] }}/s</small></span
          >
        </span>
        <ResourceSpark :points="tiles.network.points" />
      </button>
    </div>

    <p v-if="notice" class="notice">{{ notice }}</p>

    <ActionMenu
      v-if="actionsOpen"
      id="res-actions"
      class="res-actions"
      :actions="actions"
      :index="actionIndex"
      @run="menu.run"
      @hover="menu.hover"
      @fit="menu.shown.value = $event"
    />

    <section v-else-if="drill === 'gpu'" class="res-drill tile-gpu" aria-label="GPU usage">
      <template v-if="tiles?.gpu">
        <div class="res-drill-head">
          <b>GPU usage · {{ tiles.gpu.value }}</b>
          <span>{{ data?.totals.gpu?.name }}</span>
          <span v-if="tiles.gpu.memory">{{ tiles.gpu.memory }} in use</span>
          <span v-if="tiles.gpu.temp">{{ tiles.gpu.temp }}</span>
        </div>
        <template v-if="tiles.gpu.points.length > 1">
          <div class="res-gpu-graph">
            <ResourceSpark :points="tiles.gpu.points" :ceiling="tiles.gpu.ceiling" />
            <div class="res-gpu-axis">
              <span>{{ tiles.gpu.ceiling }}%</span><span>{{ tiles.gpu.ceiling / 2 }}%</span
              ><span>0%</span>
            </div>
          </div>
          <div class="res-detail-time">
            <span>−{{ elapsed(tiles.gpu.points[0].age) }}</span
            ><span>Now</span>
          </div>
        </template>
        <p v-else class="res-drill-note">Waiting for samples…</p>
      </template>
    </section>
    <ResourceDrill v-else-if="drill" :kind="drill" :heat="heat" :memory="memoryParts" />

    <div v-else class="res-body">
      <div class="res-table">
        <div class="res-columns" role="presentation">
          <button
            v-for="column in COLUMNS"
            :key="column.id"
            type="button"
            :class="[`res-col-${column.id}`, { active: sort === column.id }]"
            @mousedown.prevent
            @click="setSort(column.id)"
          >
            {{ column.label }}
            <svg
              v-if="column.id === sort"
              class="res-chevron"
              :class="{ open: sort !== 'name' }"
              viewBox="0 0 24 24"
              aria-hidden="true"
            >
              <path d="m9 6 6 6-6 6" />
            </svg>
          </button>
        </div>
        <p v-if="data && rows.length === 0" class="empty">
          {{ filter ? 'Nothing running matches.' : 'Reading processes…' }}
        </p>
        <ul
          v-else
          id="res-list"
          class="res-list"
          role="listbox"
          aria-label="Apps and processes"
          @mouseenter="pointerIn = true"
          @mouseleave="pointerIn = false"
        >
          <template v-for="entry in entries" :key="entry.key">
            <li v-if="entry.kind === 'group'" class="res-group" role="presentation">
              <button
                type="button"
                :aria-expanded="!collapsed.has(entry.group)"
                @mousedown.prevent
                @click="toggleGroup(entry.group)"
              >
                <svg
                  class="res-chevron"
                  :class="{ open: !collapsed.has(entry.group) }"
                  viewBox="0 0 24 24"
                  aria-hidden="true"
                >
                  <path d="m9 6 6 6-6 6" />
                </svg>
                {{ GROUP_NAMES[entry.group] }}
                <span class="res-group-count">{{ entry.count }}</span>
              </button>
            </li>
            <li
              v-else-if="entry.kind === 'process'"
              class="res-row res-process"
              role="presentation"
            >
              <span class="res-name">
                <span class="res-text">
                  <span class="label">
                    {{ entry.process.name }}
                    <span class="res-pid">{{ entry.process.pid }}</span>
                  </span>
                  <span v-if="entry.process.role" class="res-sub">{{ entry.process.role }}</span>
                </span>
              </span>
              <span class="res-cpu">
                <template v-if="entry.process.cpu !== null">
                  <span class="res-bar" aria-hidden="true"
                    ><span :style="{ width: cpuWidth(entry.process) }"
                  /></span>
                  {{ percent(entry.process.cpu) }}
                </template>
                <template v-else>—</template>
              </span>
              <span class="res-memory">
                {{ entry.process.memory !== null ? bytes(entry.process.memory) : '—' }}
              </span>
              <span v-if="isMac" class="res-disk">
                {{
                  entry.process.disk === null
                    ? '—'
                    : entry.process.disk
                      ? `${bytes(entry.process.disk)}/s`
                      : '0'
                }}
              </span>
              <span v-else class="res-disk res-gpu">
                {{
                  entry.process.gpu === null
                    ? '—'
                    : entry.process.gpu
                      ? percent(entry.process.gpu)
                      : '0'
                }}
              </span>
            </li>
            <li
              v-else
              :id="`res-row-${entry.index}`"
              role="option"
              :aria-selected="entry.index === selectedIndex"
              class="res-row"
              :class="{
                selected: entry.index === selectedIndex,
                confirming: confirming?.key === entry.row.key,
                locked: entry.row.locked,
              }"
              v-tip="
                entry.row.locked
                  ? `${entry.row.label} runs as ${entry.row.user || 'another user'}; its use needs administrator rights to read`
                  : undefined
              "
              @mousedown.prevent
              @click="select(entry.index)"
              @dblclick="switchTo(entry.row)"
            >
              <span class="res-name">
                <RowIcon :icon="entry.row.icon" :label="entry.row.label" :size="20" />
                <span class="res-text">
                  <span class="label">
                    {{ entry.row.label }}
                    <button
                      v-if="entry.row.pids.length > 1"
                      type="button"
                      class="res-count"
                      :class="{ open: expanded.has(entry.row.key) }"
                      :aria-expanded="expanded.has(entry.row.key)"
                      v-tip="
                        `${entry.row.pids.length} processes · ${expanded.has(entry.row.key) ? 'hide (←)' : 'show (→)'}`
                      "
                      @mousedown.prevent
                      @click.stop="toggleExpand(entry.row)"
                    >
                      {{ entry.row.pids.length }}
                      <svg class="res-chevron" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="m9 6 6 6-6 6" />
                      </svg>
                    </button>
                  </span>
                  <span v-if="entry.row.subtitle" class="res-sub">{{ entry.row.subtitle }}</span>
                </span>
              </span>
              <span v-if="confirming?.key === entry.row.key" class="res-confirm" role="alert">
                {{ `${confirming.force ? 'Force quit' : RELAUNCH} ${entry.row.label}?` }}
                <KeyHints :hints="CONFIRM_HINTS" />
              </span>
              <template v-else>
                <span class="res-cpu">
                  <template v-if="entry.row.cpu !== null">
                    <ResourceSpark
                      v-if="!inspecting && entry.row.windowed && trendMetric === 'cpu'"
                      :points="trendSeries.series.get(entry.row.key) ?? []"
                      :ceiling="trendSeries.ceiling"
                    />
                    {{ percent(entry.row.cpu) }}
                  </template>
                  <template v-else>—</template>
                </span>
                <span class="res-memory">
                  <ResourceSpark
                    v-if="
                      !inspecting &&
                      entry.row.windowed &&
                      entry.row.memory !== null &&
                      trendMetric === 'memory'
                    "
                    :points="trendSeries.series.get(entry.row.key) ?? []"
                    :ceiling="trendSeries.ceiling"
                  />
                  {{ entry.row.memory !== null ? bytes(entry.row.memory) : '—' }}
                </span>
                <span v-if="isMac" class="res-disk">
                  {{
                    entry.row.disk === null
                      ? '—'
                      : entry.row.disk
                        ? `${bytes(entry.row.disk)}/s`
                        : '0'
                  }}
                </span>
                <span v-else class="res-disk res-gpu">
                  {{
                    entry.row.gpu === null || entry.row.gpu === undefined
                      ? '—'
                      : entry.row.gpu
                        ? percent(entry.row.gpu)
                        : '0'
                  }}
                </span>
              </template>
            </li>
          </template>
        </ul>
      </div>
      <ResourceDetailPane
        v-if="inspecting && current"
        :row="current"
        :detail="detail"
        @switch="switchTo(current)"
        @quit="askQuit"
        @reveal="reveal"
        @close="detailOpen = false"
      />
    </div>

    <footer class="footer">
      <KeyHints
        :hints="actionsOpen ? MENU_HINTS : drill ? [{ keys: 'esc', label: 'back' }] : LIST_HINTS"
      />
      <span
        v-if="data"
        v-tip="
          `${data.processes} processes
Each refresh takes ${tickMs} ms`
        "
      >
        <template v-if="data.battery">{{ batteryText(data.battery) }} · </template>
        {{ data.totals.diskTotal ? `${bytes(data.totals.diskFree)} free` : '' }}
        <template v-if="!data.battery">· up {{ uptime(data.uptime) }}</template>
      </span>
    </footer>
  </div>
</template>

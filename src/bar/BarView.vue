<script setup lang="ts">
  import './bar.css';
  import {
    computed,
    defineAsyncComponent,
    nextTick,
    onMounted,
    onUnmounted,
    reactive,
    ref,
    shallowRef,
    watch,
  } from 'vue';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import {
    dispatch,
    errorMessage,
    recordViewOpen,
    getSnapshot,
    hideBar,
    launchApp,
    quickLook,
    pageReady,
    editBinding,
    windowFocus,
    windowClose,
    appQuit,
    openFile,
    openSetting,
    openNotes,
    openSettings,
    updateInstallNow,
    updateWaiting,
    checkForUpdates,
    setActiveMode,
    revealFile,
    setBarHeight,
    startBarDrag,
    barMove,
    barMoveEnd,
    launchGroup,
    prepareGrid,
    warmSuggestions,
    allowProtectedFolders,
    captureEvent,
    systemStats,
    captureRecording,
    openUrl,
    resourcesQuit,
    volumeKey,
    pickColor,
  } from '../api';
  import ResourcesView from './ResourcesView.vue';
  import NetworkView from './NetworkView.vue';
  import SoundView from './SoundView.vue';
  import SoundDrawer from './SoundDrawer.vue';
  import NetworkCard from './NetworkCard.vue';
  import PortCard from './PortCard.vue';
  import { useNetworkSummary } from './network';
  import DeviceCard from './DeviceCard.vue';
  import ResultList from './ResultList.vue';
  import FooterWeather from './FooterWeather.vue';
  import TickerCard from './TickerCard.vue';
  import WeatherCard from './WeatherCard.vue';
  import ColorCard from './ColorCard.vue';
  import ActionMenu from '../components/ActionMenu.vue';
  import { useActionMenu, type MenuAction } from '../components/actionMenu';
  import { vTip } from '../tip';
  import { isMac } from '../keys';
  import { barShown } from '../visibility';
  import { clock } from '../format';
  import { useLater } from '../poll';
  import { useWindowListener } from '../windowEvents';
  import NowPlayingStrip from './NowPlayingStrip.vue';
  import FocusStrip from './FocusStrip.vue';
  import { dragOut } from './dragOut';
  import { GLYPHS } from './glyphs';
  import { useNowPlaying } from './nowPlaying';
  import { useFooterStats } from './footerStats';
  import { bindingForAlias, groups } from './rows';
  import { createLineup, scopedText, type Clears, type RowAction } from './lineup';
  import { footerFit } from './footerFit';
  import { colonEmojiQuery, isEmojiColon, takeEmojiScope } from './emoji/query';
  import { useDevices } from './useDevices';
  import { usePower } from './usePower';
  import { useTimers } from './useTimers';
  import { useCalendar } from './useCalendar';
  import { useRunKey } from './useRunKey';
  import { useSuggest } from './useSuggest';
  import { useVoice } from './useVoice';
  import { useTypeAhead } from './useTypeAhead';
  import {
    QUERY_MAX_LINES,
    flattenQueryNewlines,
    queryBoxHeight,
    queryDocumentCaret,
    queryLineCount,
  } from './queryField';
  import { pastAnswers, rememberAnswer } from './answerHistory';
  import { useTickerCard } from './useTickerCard';
  import { useWeatherCard } from './useWeatherCard';
  import { useColorCard } from './useColorCard';
  import {
    isSnapshot,
    type Binding,
    type Snapshot,
    type SystemStats,
    type SuggestResponse,
    type VolumeShown,
  } from '../types';
  // Views used now and then load on demand, and are fetched in the background on the first
  // summon, so startup parses less and opening one later doesn't wait.
  import type ClipboardViewComponent from './ClipboardView.vue';
  import type TypingViewComponent from '../typing/TypingView.vue';
  import type ShellViewComponent from '../shell/ShellView.vue';
  import type EmojiGridComponent from './EmojiGrid.vue';
  const loadClipboard = () => import('./ClipboardView.vue');
  const loadTyping = () => import('../typing/TypingView.vue');
  const loadShell = () => import('../shell/ShellView.vue');
  const loadPreview = () => import('./FilePreviewPane.vue');
  const loadEmojiGrid = () => import('./EmojiGrid.vue');
  const ClipboardView = defineAsyncComponent(loadClipboard);
  const TypingView = defineAsyncComponent(loadTyping);
  const ShellView = defineAsyncComponent(loadShell);
  const FilePreviewPane = defineAsyncComponent(loadPreview);
  const EmojiGrid = defineAsyncComponent(loadEmojiGrid);
  let prefetched = false;
  function prefetchViews() {
    if (prefetched) return;
    prefetched = true;
    for (const load of [loadClipboard, loadTyping, loadShell, loadPreview, loadEmojiGrid]) {
      void load().catch(() => (prefetched = false));
    }
    void import('./emoji/catalog').then((mod) => mod.loadCatalog()).catch(() => undefined);
  }

  const root = ref<HTMLElement | null>(null);
  const inputEl = ref<HTMLTextAreaElement | null>(null);
  // Off-screen copy of the query, wrapped the same way, so the field's height isn't
  // measured by collapsing the textarea itself.
  const queryMeasureEl = ref<HTMLElement | null>(null);
  const queryGhostEl = ref<HTMLElement | null>(null);
  // Replaced whole on every change, never edited in place, so neither needs deep tracking.
  const snapshot = shallowRef<Snapshot | null>(null);
  const query = ref('');
  // A search narrowed to one kind of result (files, bookmarks, settings, apps). It shows as a
  // label before the text, and is sent to Rust as the bang it stands for, which still works
  // typed: "!f " becomes the Files label.
  interface Scope {
    bang: string;
    name: string;
  }
  const SCOPES: Record<string, Scope> = {
    f: { bang: 'f', name: 'Files' },
    file: { bang: 'f', name: 'Files' },
    files: { bang: 'f', name: 'Files' },
    bm: { bang: 'bm', name: 'Bookmarks' },
    bookmark: { bang: 'bm', name: 'Bookmarks' },
    bookmarks: { bang: 'bm', name: 'Bookmarks' },
    set: { bang: 'set', name: 'Settings' },
    settings: { bang: 'set', name: 'Settings' },
    app: { bang: 'app', name: 'Apps' },
    apps: { bang: 'app', name: 'Apps' },
    emoji: { bang: 'emoji', name: 'Emoji' },
  };
  const scope = ref<Scope | null>(null);
  /** `:fire` or the Emoji scope. A colon and digits (`:3000`) stays a port lookup. */
  function emojiActive(): boolean {
    return scope.value?.bang === 'emoji' || (!scope.value && isEmojiColon(query.value));
  }
  const emojiQuery = computed(() => {
    if (scope.value?.bang === 'emoji') return colonEmojiQuery(query.value) ?? query.value.trim();
    return colonEmojiQuery(query.value) ?? '';
  });
  const emojiGrid = ref<InstanceType<typeof EmojiGridComponent> | null>(null);
  /** What Rust sees: the text, behind its scope's bang when there is one. */
  function typedText(): string {
    return scopedText(scope.value, query.value);
  }
  /** What was sent for the reply the rows show, scope bang included, so voice can tell
   *  its results from an earlier search of the same words. */
  const lastTyped = ref('');
  /** While the box shows words from the mic, bug captures omit that text. */
  const voiceRedact = ref(false);
  const mode = ref<'search' | 'recent'>('recent');
  const notice = ref<string | null>(null);
  const loadError = ref<string | null>(null);

  // Views that take over the bar. Workspaces (typing and Shell) stick: every open lands back
  // in them until Esc leaves. Esc to the main bar only parks a workspace; a second Esc there
  // clears it. Clipboard is a picker: it sticks until something is picked.
  type View = 'root' | 'clip' | 'typing' | 'shell' | 'resources' | 'network' | 'sound';
  const WORKSPACES = ['typing', 'shell'];
  const MODE_NAMES: Record<string, string> = {
    typing: 'typing test',
    shell: 'Shell',
  };
  const view = ref<View>('root');
  const emojiOpen = computed(() => view.value === 'root' && emojiActive());
  const parked = ref('');
  // A view is mounted on first use and then kept, so its state survives leaving it.
  const visited = reactive<Record<string, boolean>>({});
  const clipMode = computed(() => view.value === 'clip');
  const typingMode = computed(() => view.value === 'typing');
  const shellMode = computed(() => view.value === 'shell');
  // Shell commands, from > or !sh; a command never runs on unscoped Enter.
  const shellQuery = ref('');
  const shellView = ref<InstanceType<typeof ShellViewComponent> | null>(null);
  const SHELL_PREFIX = /^\s*(?:>|!(?:sh|shell)(?:\s|$))\s*/i;
  const clipQuery = ref('');
  const resourcesView = ref<InstanceType<typeof ResourcesView> | null>(null);
  const networkView = ref<InstanceType<typeof NetworkView> | null>(null);
  const soundView = ref<InstanceType<typeof SoundView> | null>(null);
  // The volume keys while the bar is open (volume_keys.rs): levels over the bottom of the
  // bar for a moment after each press. The Sound view already shows them, so not there.
  const volumeShown = shallowRef<VolumeShown | null>(null);
  let volumeTimer = 0;
  /** The pointer is on the drawer or dragging in it: it stays up. */
  let volumeHeld = false;
  /** The Sound view grew out of the drawer, so it rises from there. */
  const soundGrown = ref(false);
  function showVolume(shown: VolumeShown) {
    if (view.value === 'sound') return;
    volumeShown.value = shown;
    hideVolumeLater();
  }
  function hideVolumeLater() {
    window.clearTimeout(volumeTimer);
    if (volumeHeld) return;
    volumeTimer = window.setTimeout(() => (volumeShown.value = null), 2000);
  }
  function holdVolume(on: boolean) {
    volumeHeld = on;
    hideVolumeLater();
  }
  watch(volumeShown, (shown) => {
    if (!shown) volumeHeld = false;
  });
  const VOLUME_KEYS: Record<string, 'up' | 'down' | 'mute'> = {
    AudioVolumeUp: 'up',
    AudioVolumeDown: 'down',
    AudioVolumeMute: 'mute',
  };
  /** The Sound view, with `key` (master or an app) picked: from the drawer or Alt+Mute. */
  async function openSound(key: string | null) {
    soundGrown.value = !!volumeShown.value && view.value !== 'sound';
    volumeShown.value = null;
    volumeHeld = false;
    window.clearTimeout(volumeTimer);
    if (view.value !== 'sound') openView('sound');
    await nextTick();
    if (key) soundView.value?.select(key);
  }
  const clipView = ref<InstanceType<typeof ClipboardViewComponent> | null>(null);
  const typingView = ref<InstanceType<typeof TypingViewComponent> | null>(null);
  // Other computers asking to join sync; checked when the bar opens and every minute.
  const devices = useDevices(notice);
  const { devicesWaiting, answerDevice } = devices;
  // Alt+1..9 (⌘1..9 on a Mac) runs the Nth row.
  const runKey = useRunKey();
  const { RUN_KEY, showNumbers } = runKey;

  // Reopening soon after closing returns to the view and text it closed on.
  let hiddenAt = 0;
  let hiddenAtWall = 0;
  /** How long the bar has been hidden: the monotonic clock, unless the wall clock saw more
   *  (the webview's clock can stand still while the computer sleeps). */
  function hiddenFor(): number {
    if (!hiddenAt) return 0;
    return Math.max(performance.now() - hiddenAt, Date.now() - hiddenAtWall);
  }
  // After this long hidden, the bar opens fresh on the main bar instead of where it was.
  const FRESH_AFTER_MS = 5 * 60 * 1000;

  // Ctrl+K's menu, over the results.
  const menu = useActionMenu(() => actions.value);
  const { open: actionsOpen, index: actionIndex } = menu;

  watch(emojiOpen, (open) => {
    if (open) actionsOpen.value = false;
  });
  let unlistens: UnlistenFn[] = [];
  // A list caught up a moment after a quit or close; dropped if the bar goes first.
  const later = useLater();
  let observer: ResizeObserver | null = null;

  // Power commands ("shutdown in 30m"): what the typed text would do, and running it.
  const { powerRow, runPower, cancelPower } = usePower({ query, notice });

  // Countdown timers ("timer 5m") and focus sessions ("focus 50m"): starting and ending
  // one. The clock only moves while the bar shows.
  const { startTimer, cancelTimer, now: timerNow } = useTimers({ snapshot, query, notice });
  const focusNow = computed(() => snapshot.value?.timers?.find((timer) => timer.focus) ?? null);

  // `cal` lists the day. A meeting about to start leads the empty bar.
  const calendar = useCalendar();
  const calendarChip = computed(() => calendar.chip());
  /** The footer chip. A scope blanks the text the rows are built from, so `agenda`
   *  would never lead and the soon-meeting row would stay in front. */
  function showCalendar() {
    scope.value = null;
    query.value = 'agenda';
    void nextTick(() => {
      const input = inputEl.value;
      input?.focus();
      input?.setSelectionRange(input.value.length, input.value.length);
    });
  }

  // The rows, which one is selected, and what Enter and the action menu do with it.
  const lineup = createLineup(
    {
      snapshot: () => snapshot.value,
      // Read through the clocks that tick while a countdown or a meeting shows, so the
      // rows keep up with them.
      now: () => Math.max(timerNow.value, calendar.now.value, clock.value, Date.now()),
      query: () => query.value,
      scope: () => scope.value,
      parkedName: () => MODE_NAMES[parked.value] ?? '',
      power: () => powerRow.value,
      agenda: () => calendar.agenda.value,
      pastAnswers: () => pastAnswers.value,
      // The emoji grid covers the results, including in the moment before it mounts.
      covered: () => emojiOpen.value,
      previewing: () => previewOpen.value,
    },
    // A quit that stopped waiting takes its prompt with it.
    () => (notice.value = null)
  );
  const { rows: items, selected, selectedRow: selectedItem, hover } = lineup;
  const portConfirmText = lineup.confirmText;
  const sections = computed(() => groups(items.value));

  const { scheduleSuggest } = useSuggest({
    text: typedText,
    shown: () => lineup.reply.value?.items ?? [],
    powerRow,
    apply: applySuggestions,
    notice,
    trace,
  });

  // Type-ahead: the rest of what Enter would act on, drawn faintly after the cursor.
  const typeAhead = useTypeAhead({
    query,
    inputEl,
    snapshot,
    scoped: () => scope.value !== null || isEmojiColon(query.value),
    items,
    selectedItem,
  });
  const { ghost, trackCaret } = typeAhead;

  /** The drag-to-move key: ⌘ on a Mac, where Ctrl+click is a right-click; Ctrl elsewhere. */
  function moveKeyOnly(event: KeyboardEvent | MouseEvent): boolean {
    const key = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    return key && !event.altKey && !event.shiftKey;
  }

  /** ⌘-drag (Ctrl-drag on Windows) anywhere on the bar moves it; plain clicks and drags
   *  work as before. */
  function dragWithCtrl(event: MouseEvent) {
    if (event.button !== 0 || !moveKeyOnly(event)) return;
    event.preventDefault();
    event.stopPropagation();
    const fromX = event.screenX;
    const fromY = event.screenY;
    void startBarDrag()
      .then((start) => {
        // On a Mac the page moves the bar: it follows the pointer once a frame, and the
        // grid shows where it snaps until the button comes up.
        if (start) followPointer(fromX, fromY, start);
      })
      .catch((error) => {
        console.error('Ctrl+drag failed', error);
        notice.value = `Couldn't move the bar: ${errorMessage(error)}`;
      });
  }

  function followPointer(fromX: number, fromY: number, [left, top, scale]: number[]) {
    let next: [number, number] | null = null;
    let frame = 0;
    const move = (event: MouseEvent) => {
      next = [
        Math.round(left + (event.screenX - fromX) * scale),
        Math.round(top + (event.screenY - fromY) * scale),
      ];
      if (!frame) {
        frame = requestAnimationFrame(() => {
          frame = 0;
          if (next) void barMove(next[0], next[1]).catch(() => undefined);
        });
      }
    };
    const drop = () => {
      window.removeEventListener('mousemove', move, true);
      window.removeEventListener('mouseup', drop, true);
      cancelAnimationFrame(frame);
      const last = next;
      void (last ? barMove(last[0], last[1]) : Promise.resolve())
        .then(() => barMoveEnd())
        .catch(() => undefined);
    };
    window.addEventListener('mousemove', move, true);
    window.addEventListener('mouseup', drop, true);
  }

  // Bug captures (Ctrl+R and Ctrl+Shift+S, unless turned off in Settings): while one runs,
  // the bar logs what it does.
  const capturing = ref(false);
  function scrubVoice(data: unknown): unknown {
    if (!data || typeof data !== 'object') return data;
    if (Array.isArray(data)) return data.map(scrubVoice);
    const copy: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(data as Record<string, unknown>)) {
      if (key === 'text') continue;
      if (key === 'label' && query.value && value === query.value) continue;
      copy[key] = scrubVoice(value);
    }
    return copy;
  }

  function trace(kind: string, data: unknown) {
    if (!capturing.value) return;
    void captureEvent(kind, voiceRedact.value ? scrubVoice(data) : data).catch(() => undefined);
  }
  void captureRecording()
    .then((on) => (capturing.value = on))
    .catch(() => undefined);
  void listen<boolean>('capture-state', (event) => {
    capturing.value = event.payload;
    // Everything a snapshot needs to explain its one frame, and where a recording begins.
    if (event.payload) {
      trace('start', {
        text: query.value,
        completion: ghost.value,
        mode: mode.value,
        view: view.value,
        selected: selected.value,
        notice: notice.value,
        rows: items.value.map((item) => ({
          section: item.section,
          kind: item.kind,
          label: item.label,
          hint: item.hint,
        })),
      });
    }
  }).then((unlisten) => unlistens.push(unlisten));
  watch(query, (text) => trace('text', { text }));
  watch(selected, (index) => trace('selected', { index, label: items.value[index]?.label }));
  watch(notice, (text) => text && trace('notice', { text }));

  // Ctrl+K (⌘K on a Mac) lists what else the selected row, or the typed text, can do.
  const actions = computed<MenuAction[]>(() =>
    lineup.actions.value.map(({ label, keys, action }) => ({
      label,
      keys,
      run: () => perform(action),
    }))
  );

  // CPU, GPU, memory and disk as meters in a slim footer, from readings the app sends
  // twice a second while the bar shows (Settings › General can turn it off).
  const footerStats = useFooterStats();
  const meters = footerStats.footer;
  const statsShown = computed(() => snapshot.value?.showStats !== false && meters.value !== null);

  /** Only the main bar shows the footer; other views let readings pass. */
  function takeStats(next: SystemStats) {
    if (snapshot.value?.showStats === false || view.value !== 'root') return;
    footerStats.push(next);
  }

  // The network card ("ping", "ip"): its numbers refresh each second while it shows, and
  // the footer's chip says when the line is in trouble (net.rs decides when).
  const netCardShown = computed(
    () => view.value === 'root' && items.value.some((row) => row.kind === 'netCard')
  );
  const netSummary = useNetworkSummary(netCardShown);
  const netAlert = computed(() => (statsShown.value ? (meters.value?.network ?? null) : null));
  const netAlertText = computed(() => {
    const alert = netAlert.value;
    if (!alert) return '';
    if (alert.kind === 'offline') return 'Offline';
    if (alert.kind === 'drop') return 'Dropping';
    return `${Math.round(alert.ms)} ms`;
  });

  // Port rows ("port 3000", "ports"): Enter shows the process in Resources; Ctrl+K quits it
  // (a second Enter confirms, as in Resources), copies its PID or opens its local page.
  const resourcesFilter = ref('');
  function showInResources(pid: number) {
    query.value = '';
    resourcesFilter.value = String(pid);
    enter('resources');
  }

  async function quitPort(pid: number, name: string, force: boolean) {
    lineup.disarm();
    try {
      await resourcesQuit(name, [pid], force);
      notice.value = `${force ? 'Force quit' : 'Quit'} ${name}.`;
      later(scheduleSuggest, 400);
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  // What's playing, as a small chip at the end of the search bar.
  const media = useNowPlaying();
  const playingNow = computed(() => media.shown.value);

  // An update downloaded and put off with Later: a button beside Settings installs it.
  const updateReady = ref<string | null>(null);
  void updateWaiting()
    .then((version) => (updateReady.value = version))
    .catch(() => undefined);
  function installUpdate() {
    updateReady.value = null;
    void updateInstallNow().catch((error) => (notice.value = errorMessage(error)));
  }

  // "Check for updates" typed in the bar, as Settings does it. Kept apart from the notice,
  // which each suggest reply overwrites; typing again clears it.
  const updateCheck = ref<string | null>(null);
  function checkUpdatesFromBar() {
    updateCheck.value = 'Checking for updates…';
    const show = (text: string) => {
      if (updateCheck.value) updateCheck.value = text;
    };
    void checkForUpdates()
      .then(show)
      .catch((error) => show(errorMessage(error)));
  }

  // The page's keys from the start, ahead of anything the app sends.
  useWindowListener('keydown', onKey, true);
  useWindowListener('keydown', trackModifiers, true);
  useWindowListener('keyup', trackModifiers, true);
  useWindowListener('keyup', onKeyUp, true);
  useWindowListener('blur', onBlur);
  // A drop lands outside the page's key events, so the pointer corrects what's held.
  useWindowListener('mousemove', trackModifiers, true);

  function onShown() {
    barShown.value = true;
    void updateWaiting()
      .then((version) => (updateReady.value = version))
      .catch(() => undefined);
    resumeTimers();
    prefetchViews();
    sentHeight = 0;
    // Resend whatever height the field is at, in case the window changed while hidden.
    syncHeight();
    // Opens the connection to the suggestion service before the first keystroke.
    void warmSuggestions().catch(() => undefined);
    void devices.loadDevices();
    // Hidden over five minutes: start over on the main bar, as with returning to modes
    // turned off.
    const stale = hiddenFor() > FRESH_AFTER_MS;
    if (stale && parked.value) void setActiveMode('').catch(() => undefined);
    if (stale || (snapshot.value && !snapshot.value.returnToMode)) {
      parked.value = '';
      view.value = 'root';
      resetForSummon();
      scheduleSuggest();
      void focusInput();
      return;
    }
    // Still inside a view (a workspace, or a picker mid-search): reopen right there.
    if (view.value === 'resources') resourcesView.value?.start();
    if (view.value === 'network') networkView.value?.start();
    if (view.value === 'sound') soundView.value?.start();
    // Copies made while the bar was hidden.
    if (view.value === 'clip') void clipView.value?.refresh();
    if (view.value !== 'root') return;
    if (WORKSPACES.includes(parked.value)) {
      enter(parked.value as View);
      return;
    }
    // The main bar keeps its text only briefly.
    const limit = (snapshot.value?.resumeSeconds ?? 120) * 1000;
    const recent = hiddenAt > 0 && limit > 0 && hiddenFor() < limit;
    // A scoped search (files, apps, settings, notes) sticks until something is picked.
    const picker = scope.value !== null || /^!(note|notes)\b/i.test(query.value);
    if (!recent && !picker) resetForSummon();
    // The empty bar's list changes while hidden (apps found after startup, a launch, a
    // search), and the text is unchanged, so nothing else would refresh it.
    if (!query.value) scheduleSuggest();
    void focusInput();
  }

  function onHidden() {
    barShown.value = false;
    hiddenAt = performance.now();
    pauseTimers();
    hiddenAtWall = Date.now();
    resourcesView.value?.stop();
    networkView.value?.stop();
    soundView.value?.stop();
    typingView.value?.pause();
  }

  onMounted(async () => {
    // Listened for all at once, while the settings load.
    const listening = Promise.all([
      listen('bar-shown', onShown),
      listen<string | null>('update-waiting', (event) => (updateReady.value = event.payload)),
      // Startup's unseen draw, again once the apps are found, so the first summon has them.
      listen('bar-redraw', () => {
        if (!query.value) scheduleSuggest();
      }),
      listen('bar-hidden', onHidden),
      listen<SystemStats>('stats', (event) => takeStats(event.payload)),
      // A zephyr:// link: text to type in, or why the link was refused. Links never run
      // anything from the bar (search links open their page from the app), and the app
      // refuses shell text.
      listen<{ query: string; notice: string | null }>('bar-input', (event) => {
        const { query: text, notice: refused } = event.payload;
        if (refused) {
          notice.value = refused;
          return;
        }
        query.value = text;
        void focusInput();
      }),
      listen('clipboard-shown', () => openClip('')),
      listen<VolumeShown>('sound-key', (event) => showVolume(event.payload)),
      listen<string | null>('sound-open', (event) => void openSound(event.payload)),
      // A hotkey the user gave a mode or scoped search (Settings > Shortcuts).
      listen<string>('bar-open', (event) => {
        query.value = '';
        openView(event.payload);
      }),
      listen('bar-focus', () => {
        void focusInput();
      }),
      listen<unknown>('state-changed', (event) => {
        if (!isSnapshot(event.payload)) return;
        snapshot.value = event.payload;
      }),
    ]);
    try {
      const loaded = await getSnapshot();
      // A change that arrived meanwhile is newer.
      snapshot.value ??= loaded;
      const remembered = snapshot.value.activeMode;
      if (snapshot.value.returnToMode && MODE_NAMES[remembered]) {
        parked.value = remembered;
        if (WORKSPACES.includes(remembered)) enter(remembered as View);
      }
    } catch (error) {
      loadError.value = errorMessage(error);
    }
    void devices.loadDevices(true);
    unlistens.push(...(await listening));

    if (root.value) {
      applyQueryHeight();
      observer = new ResizeObserver(() => syncHeight());
      observer.observe(root.value);
      syncHeight();
    }
    // One sample now, so the footer is already there the first time the bar opens instead of
    // popping in a second later.
    if (snapshot.value?.showStats !== false) {
      void systemStats()
        .then((next) => {
          if (!meters.value) takeStats(next);
        })
        .catch(() => undefined);
    }
    await focusInput();
    scheduleSuggest();
    // Drawn with its content, the bar goes back off screen until it's summoned (window.rs).
    pageReady();
  });

  /** Alt+Tab away: the Alt reached the bar, its release didn't. */
  function onBlur() {
    movable.value = false;
    closeOnEscapeUp = false;
    runKey.reset();
  }

  // Timers that only matter while the bar shows: the check for computers asking to join sync,
  // and what's-playing's clock. They stop while it's hidden, as does the countdown's clock.
  function pauseTimers() {
    devices.pause();
    media.pause();
  }

  function resumeTimers() {
    devices.resume();
    media.resume();
  }
  onUnmounted(() => {
    observer?.disconnect();
    for (const unlisten of unlistens) unlisten();
  });

  watch(selected, () => {
    actionsOpen.value = false;
  });

  /** Views the empty bar can offer, counted each time one opens so the busiest come first. */
  const COUNTED_VIEWS = ['clip', 'network', 'resources', 'shell', 'sound', 'typing'];

  watch(view, async () => {
    if (COUNTED_VIEWS.includes(view.value)) {
      void recordViewOpen(view.value).catch(() => undefined);
    }
    await nextTick();
    syncHeight();
    if (view.value === 'root') {
      scheduleSuggest();
      void focusInput();
    } else if (view.value === 'shell') {
      void shellView.value?.focus();
    }
  });

  /** Clipboard history with `text` searched; already open, it starts over with the latest. */
  function openClip(text: string) {
    clipQuery.value = text;
    if (view.value === 'clip') void clipView.value?.reopen(text);
    else enter('clip');
  }

  /** Enters a view. Workspaces become the place the bar returns to. */
  function enter(next: View) {
    actionsOpen.value = false;
    visited[next] = true;
    view.value = next;
    if (WORKSPACES.includes(next) && parked.value !== next) {
      parked.value = next;
      void setActiveMode(next).catch(() => undefined);
    }
  }

  /** Enters the shell carrying text; a shell kept from earlier takes the new text too. */
  function enterShell(text: string) {
    shellQuery.value = text;
    if (shellView.value && text) shellView.value.text = text;
    enter('shell');
  }

  /** Esc or Backspace out of a view: back to the main bar, with a workspace left parked. */
  function leave() {
    view.value = 'root';
  }

  /** System Resources' "Search the web": a Google search, from the main bar. */
  function searchFromResources(name: string) {
    leave();
    void run(name, false);
  }

  /** Set by Esc's press at the root; its release closes the bar. Only that same press may:
   *  every other Esc press clears it, so the one that backs out of a view never also closes. */
  let closeOnEscapeUp = false;

  function onKeyUp(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !closeOnEscapeUp) return;
    closeOnEscapeUp = false;
    if (view.value !== 'root') return;
    event.preventDefault();
    closeFromRoot();
  }

  /** Esc on the main bar: forget the parked workspace, then close. */
  function closeFromRoot() {
    if (parked.value) {
      parked.value = '';
      void setActiveMode('').catch(() => undefined);
    }
    void hideBar();
  }

  function openView(id: string) {
    const typed = query.value;
    query.value = '';
    const back = id === 'back';
    if (back) id = parked.value;
    if (id === 'shell') {
      enterShell(back ? '' : typed.trim().replace(/^\$\s+/, ''));
    } else if (id === 'typing') {
      enter(id);
    } else if (id === 'clip') {
      openClip('');
    } else if (id === 'sound') {
      enter('sound');
    } else if (id === 'network') {
      enter('network');
    } else if (id === 'speedtest') {
      // Into the Network view, where the test shows; a view kept open already has it.
      enter('network');
      void nextTick(() => networkView.value?.runSpeedTest());
    } else if (id === 'update') {
      checkUpdatesFromBar();
      void focusInput();
    } else if (id === 'resources') {
      resourcesFilter.value = '';
      enter('resources');
    } else if (id === 'notes') {
      // Notes opens its own windows rather than a view, so it's counted here.
      void recordViewOpen('notes').catch(() => undefined);
      void openNotes();
    } else if (id === 'ip') {
      query.value = 'ip';
      void focusInput();
    } else if (id === 'pick-color') {
      void pickColor().catch((error) => (notice.value = errorMessage(error)));
    } else if (id.startsWith('group:')) {
      void launchGroup(id.slice(6)).catch((error) => (notice.value = errorMessage(error)));
    } else if (id.startsWith('scope:')) {
      scope.value = SCOPES[id.slice(6)] ?? null;
      void focusInput();
    }
  }

  watch(query, () => {
    const flat = flattenQueryNewlines(query.value);
    if (flat !== query.value) {
      const field = inputEl.value;
      const start = field?.selectionStart ?? 0;
      const end = field?.selectionEnd ?? start;
      const caretStart = flattenQueryNewlines(query.value.slice(0, start)).length;
      const caretEnd = flattenQueryNewlines(query.value.slice(0, end)).length;
      query.value = flat;
      void nextTick(() => {
        field?.setSelectionRange(caretStart, caretEnd);
        trackCaret();
      });
      return;
    }
    if (!scope.value && view.value === 'root' && runAlias()) return;
    const scoped = /^!([a-z]+)\s+(.*)$/is.exec(query.value);
    if (!scope.value && scoped && SCOPES[scoped[1].toLowerCase()]) {
      scope.value = SCOPES[scoped[1].toLowerCase()];
      query.value = scoped[2];
      return;
    }
    if (!scope.value) {
      const emoji = takeEmojiScope(query.value);
      if (emoji) {
        scope.value = SCOPES.emoji;
        query.value = emoji.query;
        return;
      }
    }
    if (/^!type$/i.test(query.value.trim()) && query.value.endsWith(' ')) {
      query.value = '';
      enter('typing');
      return;
    }
    // > opens the shell at once; !sh and !shell wait for a space so !shop still works.
    const shell = SHELL_PREFIX.exec(query.value);
    if (shell && (query.value.trimStart().startsWith('>') || /\s$/.test(shell[0]))) {
      const text = query.value.slice(shell[0].length);
      query.value = '';
      enterShell(text);
      return;
    }
    const clip = /^!clip(?:\s+(.*))?$/i.exec(query.value);
    if (clip) {
      query.value = '';
      openClip(clip[1] ?? '');
      return;
    }
    actionsOpen.value = false;
    notice.value = null;
    if (query.value) updateCheck.value = null;
    if (emojiActive()) return;
    scheduleSuggest();
  });

  watch(scope, (next) => {
    // File search is the first use of Desktop, Documents and Downloads, so macOS asks now,
    // in context, rather than at launch.
    if (next?.bang === 'f' && snapshot.value && !snapshot.value.protectedFolders) {
      void allowProtectedFolders().catch(() => undefined);
    }
    if (next?.bang === 'emoji') return;
    scheduleSuggest();
  });

  /** Clears the main bar's text and selection; views and the parked workspace are untouched. */
  function resetForSummon() {
    query.value = '';
    scope.value = null;
    lineup.select(-1);
    notice.value = null;
    updateCheck.value = null;
  }

  async function focusInput() {
    await nextTick();
    inputEl.value?.focus();
    inputEl.value?.select();
  }

  // Every view is the bar's one fixed size, so the window (and its blur) always matches the
  // panel exactly. Views used to widen the window without widening the panel. A wrapped
  // query adds its extra lines on top of that size.
  // The last height sent, so an unchanged layout doesn't cross to Rust again; forgotten on
  // each summon, in case the window was resized meanwhile.
  let sentHeight = 0;
  function syncHeight() {
    if (!root.value) return;
    const rect = root.value.getBoundingClientRect();
    const height = Math.ceil(rect.height);
    if (height === sentHeight) return;
    sentHeight = height;
    trace('size', { height, width: Math.ceil(rect.width) });
    void setBarHeight(height).catch(() => (sentHeight = 0));
  }

  // The last box applied to the field, so a ResizeObserver tick that changes nothing
  // doesn't write height again (that write is what would flicker the window).
  let queryFit = '';

  /** One line stays the old input's box. More lines raise the field and the window by
   *  the same amount, so the results underneath keep the rows they had. */
  function applyQueryHeight() {
    const measure = queryMeasureEl.value;
    const field = inputEl.value;
    const bar = root.value;
    if (!measure || !field || !bar) return;
    const style = getComputedStyle(measure);
    const line = parseFloat(style.lineHeight);
    const pad = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
    const border = parseFloat(style.borderTopWidth) + parseFloat(style.borderBottomWidth);
    if (!(line > 0)) return;
    const full = measure.getBoundingClientRect().height;
    const lines = queryLineCount(full, line, pad, border);
    const height = queryBoxHeight(line, pad, border, lines);
    const one = queryBoxHeight(line, pad, border, 1);
    const extra = Math.max(0, height - one);
    const overflows =
      queryLineCount(full, line, pad, border, QUERY_MAX_LINES + 1) > QUERY_MAX_LINES;
    const overflow = overflows ? 'auto' : 'hidden';
    const signature = `${height}|${extra}|${overflow}`;
    if (signature !== queryFit) {
      queryFit = signature;
      field.style.height = `${height}px`;
      field.style.overflowY = overflow;
      bar.style.setProperty('--query-extra', `${extra}px`);
      syncHeight();
      if (previewOpen.value) measurePreview();
    }
    revealQueryCaret(field);
    syncQueryGhost();
  }

  /** Programmatic text (voice, a cleared field) doesn't scroll the caret into view. */
  function revealQueryCaret(field: HTMLTextAreaElement) {
    const end = field.value.length;
    const start = field.selectionStart ?? 0;
    const stop = field.selectionEnd ?? start;
    // Partials replace the whole value while the key is held; keep the latest words in view.
    if (voicePhase.value !== 'idle') {
      field.setSelectionRange(end, end);
      field.scrollTop = field.scrollHeight;
      return;
    }
    if (start === end && stop === end) field.scrollTop = field.scrollHeight;
    else if (start === 0 && stop === 0) field.scrollTop = 0;
  }

  function syncQueryGhost() {
    const field = inputEl.value;
    const ghost = queryGhostEl.value;
    if (!field || !ghost) return;
    const shift = `translateY(-${field.scrollTop}px)`;
    if (ghost.style.transform !== shift) ghost.style.transform = shift;
  }

  watch(query, () => void nextTick(applyQueryHeight));

  watch(
    queryMeasureEl,
    (el, _prev, onCleanup) => {
      if (!el) return;
      const measureObserver = new ResizeObserver(() => applyQueryHeight());
      measureObserver.observe(el);
      applyQueryHeight();
      onCleanup(() => measureObserver.disconnect());
    },
    { flush: 'post' }
  );

  watch(queryGhostEl, () => syncQueryGhost());

  watch(inputEl, (el) => {
    if (el) return;
    queryFit = '';
    root.value?.style.setProperty('--query-extra', '0px');
    syncHeight();
  });

  /** Enter never becomes a newline, including the key that commits an IME composition. */
  function blockQueryNewline(event: KeyboardEvent) {
    if (event.key === 'Enter' && event.target === inputEl.value) event.preventDefault();
  }

  function onQueryKeydown(event: KeyboardEvent) {
    if (event.key === 'Enter') {
      event.preventDefault();
      return;
    }
    if (event.isComposing || event.keyCode === 229) return;
    // Up and down move the results. A wrapped field would otherwise walk lines.
    if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      event.preventDefault();
      return;
    }
    if (event.defaultPrevented) return;
    const edge = queryEdge(event);
    const field = inputEl.value;
    if (!edge || !field) return;
    event.preventDefault();
    const range = queryDocumentCaret(
      edge,
      field.value.length,
      field.selectionStart ?? 0,
      field.selectionEnd ?? 0,
      field.selectionDirection ?? 'none',
      event.shiftKey
    );
    field.setSelectionRange(range.start, range.end, range.direction);
    field.scrollTop = edge === 'start' ? 0 : field.scrollHeight;
    syncQueryGhost();
    trackCaret();
  }

  /** Home and End cover the whole value. On a Mac, ⌘←/⌘→ do too; a textarea's own
   *  handling of those stops at the visual line. */
  function queryEdge(event: KeyboardEvent): 'start' | 'end' | null {
    if (event.altKey) return null;
    if (event.key === 'Home') return 'start';
    if (event.key === 'End') return 'end';
    if (isMac && event.metaKey && !event.ctrlKey) {
      if (event.key === 'ArrowLeft') return 'start';
      if (event.key === 'ArrowRight') return 'end';
    }
    return null;
  }

  function onQueryBeforeInput(event: InputEvent) {
    if (event.inputType === 'insertLineBreak' || event.inputType === 'insertParagraph') {
      event.preventDefault();
      return;
    }
    if (event.inputType !== 'insertFromDrop' || event.isComposing) return;
    const data = event.data;
    if (!data || !/[\r\n\u2028\u2029]/.test(data)) return;
    event.preventDefault();
    insertQueryText(flattenQueryNewlines(data));
  }

  function onQueryPaste(event: ClipboardEvent) {
    const text = event.clipboardData?.getData('text/plain');
    if (text == null || !/[\r\n\u2028\u2029]/.test(text)) return;
    event.preventDefault();
    insertQueryText(flattenQueryNewlines(text));
  }

  /** Drops the flattened text in at the caret. insertText keeps it on the field's undo stack. */
  function insertQueryText(text: string) {
    const field = inputEl.value;
    if (!field) {
      query.value += text;
      return;
    }
    field.focus();
    if (document.execCommand('insertText', false, text)) return;
    const start = field.selectionStart ?? query.value.length;
    const end = field.selectionEnd ?? start;
    query.value = query.value.slice(0, start) + text + query.value.slice(end);
    const caret = start + text.length;
    void nextTick(() => {
      field.setSelectionRange(caret, caret);
      trackCaret();
    });
  }

  /** Shows a suggest reply. */
  async function applySuggestions(
    response: SuggestResponse,
    includeRemote: boolean,
    typed: string
  ) {
    lineup.show(response, query.value);
    lastTyped.value = typed;
    mode.value = response.mode;
    notice.value = response.notice;
    // The row list is only built when a capture is recording.
    if (capturing.value)
      trace('results', {
        text: typed,
        remote: includeRemote,
        selected: selected.value,
        rows: items.value.map((item) => ({
          section: item.section,
          kind: item.kind,
          label: item.label,
        })),
      });
    await nextTick();
    syncHeight();
  }

  /** What's playing: Ctrl+Space plays or pauses anywhere in the bar; with nothing typed,
   *  Ctrl+Shift+→/← skip (with text they still select by word). Whether it took the key. */
  function mediaKey(event: KeyboardEvent): boolean {
    if (!playingNow.value || !event.ctrlKey || event.altKey || event.metaKey) return false;
    if (event.code === 'Space' && !event.shiftKey) {
      event.preventDefault();
      if (!event.repeat) media.press('toggle');
      return true;
    }
    if (
      event.shiftKey &&
      view.value === 'root' &&
      !query.value &&
      (event.key === 'ArrowRight' || event.key === 'ArrowLeft')
    ) {
      event.preventDefault();
      if (!event.repeat) media.press(event.key === 'ArrowRight' ? 'next' : 'previous');
      return true;
    }
    return false;
  }

  /** The view taking over the bar, for its keys. */
  function viewShowing(): { onKey: (event: KeyboardEvent) => void } | null {
    switch (view.value) {
      case 'clip':
        return clipView.value;
      case 'sound':
        return soundView.value;
      case 'network':
        return networkView.value;
      case 'resources':
        return resourcesView.value;
      case 'typing':
        return typingView.value;
      case 'shell':
        return shellView.value;
      default:
        return null;
    }
  }

  /** Backspace, arrows through the text, and the usual edit shortcuts. Not the keys
   *  that run a row (Enter, Alt+number, Ctrl+K, up and down). */
  function editsQuery(event: KeyboardEvent): boolean {
    if (event.altKey) return false;
    const editing =
      event.key === 'Backspace' ||
      event.key === 'Delete' ||
      event.key === 'ArrowLeft' ||
      event.key === 'ArrowRight' ||
      event.key === 'Home' ||
      event.key === 'End' ||
      event.code === 'KeyA' ||
      event.code === 'KeyC' ||
      event.code === 'KeyV' ||
      event.code === 'KeyX' ||
      event.code === 'KeyZ' ||
      event.code === 'KeyY';
    if (event.ctrlKey || event.metaKey) return editing;
    return editing || event.key.length === 1;
  }

  function onKey(event: KeyboardEvent) {
    blockQueryNewline(event);
    if (voiceKey(event)) return;
    trace('key', {
      key: event.key,
      ctrl: event.ctrlKey,
      alt: event.altKey,
      shift: event.shiftKey,
      meta: event.metaKey,
    });
    // WebKit ends a composition before the key that commits it, which then reads 229.
    if (event.isComposing || event.keyCode === 229) return;
    // A fresh Esc press closes the bar on release only if the root takes it, below.
    if (event.key === 'Escape' && !event.repeat) closeOnEscapeUp = false;
    if (event.key === 'Escape' && volumeShown.value) {
      event.preventDefault();
      volumeShown.value = null;
      return;
    }
    if (event.key === 'Tab' && !event.shiftKey && volumeShown.value) {
      event.preventDefault();
      void openSound(volumeShown.value.key);
      return;
    }
    // With the bar in front, the volume keys reach the page instead of Zephyr's hook.
    const volume = VOLUME_KEYS[event.key];
    if (volume && snapshot.value?.volumeKeys) {
      event.preventDefault();
      void volumeKey(volume, event.altKey);
      return;
    }
    // A computer asking to join sync: never plain Enter, only ⌘Y and ⌘N.
    if (devices.onKey(event)) return;
    if (mediaKey(event)) return;
    // A view that takes over the bar takes every other key.
    if (view.value !== 'root') {
      viewShowing()?.onKey(event);
      return;
    }
    // The grid covers the results. Until it mounts, `emojiGrid` is null and its
    // keys would otherwise fall through to the rows underneath.
    if (emojiOpen.value) {
      actionsOpen.value = false;
      if (emojiGrid.value?.onKey(event)) return;
    }
    if (event.key === 'Enter' && /^!(?:sh|shell)$/i.test(query.value.trim())) {
      event.preventDefault();
      query.value = '';
      enterShell('');
      return;
    }
    // !type then Enter opens the typing test too.
    if (event.key === 'Enter' && /^!type$/i.test(query.value.trim())) {
      event.preventDefault();
      query.value = '';
      enter('typing');
      return;
    }

    const modifier = event.ctrlKey || event.metaKey;
    // Ctrl+S (⌘S on a Mac) opens Settings.
    if (moveKeyOnly(event) && event.code === 'KeyS') {
      event.preventDefault();
      if (!event.repeat) void openSettings();
      return;
    }
    // Esc still leaves, and Backspace on an empty scope still drops it. Typing
    // still edits the query. Other keys act on rows the grid is covering.
    const clearsScope =
      event.key === 'Backspace' && !event.repeat && !query.value && scope.value !== null;
    if (emojiOpen.value && event.key !== 'Escape' && !clearsScope) {
      if (!editsQuery(event)) event.preventDefault();
      return;
    }
    // Ctrl+K and, while its menu is open, the menu's keys; anything else goes back to typing.
    if (menu.onKey(event)) return;

    // Right arrow or End at the end of the text takes the suggested completion.
    if (typeAhead.onKey(event)) return;

    // Shift+Space on a file previews it (plain Space still types); Esc closes the preview
    // before anything else.
    const look =
      event.key === ' ' && event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey
        ? lineup.on('shift+space')
        : null;
    if (look) {
      event.preventDefault();
      if (!event.repeat) void perform(look);
      return;
    }
    if (event.key === 'Escape' && previewShown.value) {
      event.preventDefault();
      previewOpen.value = false;
      return;
    }

    // Esc backs out of a shutdown waiting for its second Enter before it closes anything.
    if (event.key === 'Escape' && lineup.disarm()) {
      event.preventDefault();
      notice.value = null;
      return;
    }

    // Esc, or Backspace on empty text, drops a scope before anything else.
    if (
      scope.value &&
      (event.key === 'Escape' || (event.key === 'Backspace' && !event.repeat && !query.value))
    ) {
      event.preventDefault();
      scope.value = null;
      return;
    }

    // Esc closes the bar when it's let go, so the release doesn't land in the app underneath
    // (a full-screen video there took it as its own Esc and left full screen).
    if (event.key === 'Escape') {
      event.preventDefault();
      if (!event.repeat) closeOnEscapeUp = true;
      return;
    }

    // Tab would only move focus out of the search box. On the color card it steps the shades,
    // on the ticker card the chart's spans, and on the weather card the hours.
    if (event.key === 'Tab') {
      event.preventDefault();
      if (!modifier && !event.altKey) {
        if (colorCard.value) stepShade(event.shiftKey ? -1 : 1);
        else if (cardQuote.value) stepRange(event.shiftKey ? -1 : 1);
        else if (cardForecast.value) stepHour(event.shiftKey ? -1 : 1);
      }
      return;
    }

    // Alt+1..9 (⌘1..9 on a Mac) runs the Nth row, as Enter on it would.
    const index = runKey.rowFor(event);
    if (index !== null) {
      if (index < lineup.shown.value) {
        event.preventDefault();
        showNumbers.value = false;
        if (!event.repeat) chooseAt(index);
      }
      return;
    }

    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      if (colorCard.value && !modifier && !event.altKey && !event.shiftKey) {
        stepFormat(event.key === 'ArrowDown' ? 1 : -1);
        return;
      }
      lineup.move(event.key === 'ArrowDown' ? 1 : -1);
      return;
    }

    // Enter on the color card copies the chosen format.
    if (colorCard.value && !modifier && !event.altKey && !event.shiftKey && event.key === 'Enter') {
      event.preventDefault();
      if (!event.repeat) void copyColor();
      return;
    }

    // Ctrl+Enter on the weather card opens a full forecast; Enter stays on the search.
    if (
      cardForecast.value &&
      modifier &&
      !event.altKey &&
      !event.shiftKey &&
      event.key === 'Enter'
    ) {
      event.preventDefault();
      if (!event.repeat) openForecast();
      return;
    }

    // Likewise on the ticker card: the full quote.
    if (cardQuote.value && modifier && !event.altKey && !event.shiftKey && event.key === 'Enter') {
      event.preventDefault();
      if (!event.repeat) openQuote();
      return;
    }

    // Ctrl+Enter with the IP card up opens the Network view; Enter copies the address.
    if (
      netCardShown.value &&
      modifier &&
      !event.altKey &&
      !event.shiftKey &&
      event.key === 'Enter'
    ) {
      event.preventDefault();
      if (!event.repeat) openView('network');
      return;
    }

    // File actions: Ctrl+Enter shows the file in its folder, Ctrl+Shift+C copies its path.
    const show = modifier && !event.altKey && event.key === 'Enter' ? lineup.on('mod+enter') : null;
    if (show) {
      event.preventDefault();
      if (!event.repeat) void perform(show);
      return;
    }
    const copy =
      modifier && event.shiftKey && !event.altKey && event.code === 'KeyC'
        ? lineup.on('mod+shift+c')
        : null;
    if (copy) {
      event.preventDefault();
      void perform(copy);
      return;
    }

    if (event.key === 'Enter') {
      event.preventDefault();
      if (event.repeat) return;
      if (event.shiftKey) {
        // A browser opens its private window (Incognito, InPrivate); a search opens in
        // Google's AI Mode.
        if (!modifier && !event.altKey) void shiftEnter();
        return;
      }
      void accept();
    }
  }

  // The color card: a hex, a CSS color, or "color red".
  const {
    card: colorCard,
    stepFormat,
    stepShade,
    pickFormat,
    pickShade,
    copyFormat: copyColor,
  } = useColorCard({
    query,
    shown: () => !scope.value && view.value === 'root',
    menuOpen: actionsOpen,
    notice,
  });

  // The weather card: "weather", "forecast", or either with a city ("weather in tokyo").
  const { forecast, cardForecast, cardHour, stepHour, pickHour, openForecast, showWeather } =
    useWeatherCard({
      query,
      shown: () => !scope.value && view.value === 'root',
      menuOpen: actionsOpen,
      inputEl,
      notice,
      clearAfterOpen,
    });

  // Which footer pieces give way. The bar is a fixed 680px, so this follows what's
  // showing rather than the container's width.
  const footerLevel = computed(() =>
    footerFit({
      playing: !!playingNow.value,
      focus: !!focusNow.value,
      meters: statsShown.value && !!meters.value,
      gpu: !!(statsShown.value && meters.value?.gpu),
      disk: !!(statsShown.value && meters.value?.diskLow),
      net: !!netAlert.value,
      meeting: !!calendarChip.value,
      weather: !!forecast.value,
    })
  );

  // The ticker card: a stock or crypto typed on its own ("TSLA", "eth", "$aapl").
  const { cardQuote, quoteRange, stepRange, pickRange, openQuote } = useTickerCard({
    query,
    shown: () => !scope.value && view.value === 'root',
    menuOpen: actionsOpen,
    notice,
    clearAfterOpen,
  });

  // ⌘ alone on a Mac (Ctrl elsewhere) means "drag to move": the cursor and the search bar
  // say so while it's held.
  const movable = ref(false);
  let gridReady = false;
  function trackModifiers(event: KeyboardEvent | MouseEvent) {
    if (voicePhase.value !== 'idle' && 'key' in event && voiceShortcutKey(event)) {
      movable.value = false;
      return;
    }
    movable.value = moveKeyOnly(event);
    // The grid's window is made the first time Ctrl is held, so the drag never waits on it.
    if (movable.value && !gridReady) {
      gridReady = true;
      void prepareGrid().catch(() => (gridReady = false));
    }
    runKey.track(event);
  }

  /**
   * Aliases the user set (Settings > Shortcuts). A direct one fires as soon as it's typed;
   * a command's, typed and then a space, goes into that command with whatever follows. An app's or bookmark's alias waits for Enter (its row tops the list instead).
   * Returns whether it took the text.
   */
  function runAlias(): boolean {
    const text = query.value;
    const direct = bindingForAlias(snapshot.value, text);
    if (direct?.direct && text.trim() === text) {
      query.value = '';
      void runBinding(direct, '');
      return true;
    }
    const spaced = /^(\S+) (.*)$/s.exec(text);
    if (!spaced) return false;
    const binding = bindingForAlias(snapshot.value, spaced[1]);
    if (!binding || binding.direct) return false;
    if (!/^(view|scope):/.test(binding.target)) return false;
    void runBinding(binding, spaced[2]);
    return true;
  }

  async function runBinding(binding: Binding, rest: string) {
    const [kind, ...parts] = binding.target.split(':');
    const value = parts.join(':');
    if (kind === 'view' || kind === 'scope') {
      const id = kind === 'scope' ? binding.target : value;
      query.value = rest;
      openView(id);
      if (kind === 'scope') query.value = rest;
    } else if (kind === 'app') {
      await launch(value);
    } else if (kind === 'bookmark') {
      await openUrl(value).catch((error) => (notice.value = errorMessage(error)));
    } else if (kind === 'setting') {
      await openPage(value);
    } else if (kind === 'group') {
      await launchGroup(value).catch((error) => (notice.value = errorMessage(error)));
    }
  }

  /** Opens a note by its id, or a new one holding `text`. */
  async function openNote(id?: string, text?: string) {
    try {
      await openNotes(id, text);
      query.value = '';
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  async function copyText(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      query.value = '';
      await hideBar();
    } catch {
      notice.value = "Couldn't copy it";
    }
  }

  /** Opens a link, then clears what the row it came from asks to have cleared. */
  async function openLink(url: string, clears: Clears) {
    try {
      await openUrl(url);
      if (clears === 'all') clearAfterOpen();
      else if (clears !== 'nothing') query.value = '';
      if (clears === 'textAndNotice') notice.value = null;
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  /** Carries out what the lineup says a key or a menu entry does. */
  async function perform(action: RowAction | null) {
    if (!action) return;
    switch (action.do) {
      case 'copy':
        if (action.remember) rememberAnswer(action.remember.question, action.remember.answer);
        return copyText(action.text);
      case 'arm':
        lineup.arm(action.arm);
        notice.value = action.notice;
        return;
      case 'showProcess':
        return showInResources(action.pid);
      case 'quitProcess':
        return quitPort(action.pid, action.name, action.force);
      case 'view':
        return openView(action.id);
      case 'open':
        return openLink(action.url, action.clears);
      case 'settings':
        try {
          await openSettings();
        } catch (error) {
          notice.value = errorMessage(error);
        }
        return;
      case 'startTimer':
        return startTimer(action.seconds, action.label, action.focus);
      case 'cancelTimer':
        return cancelTimer(action.id, action.focus);
      case 'power':
        lineup.disarm();
        return runPower(action.preview);
      case 'cancelPower':
        return cancelPower();
      case 'note':
        return openNote(action.id);
      case 'newNote':
        return openNote(undefined, action.text);
      case 'run':
        return run(action.text, action.interpret);
      case 'launch':
        return launch(action.appId, action.window === 'new', action.window === 'private');
      case 'switch':
        return switchTo(action.handle);
      case 'closeWindow':
        return closeWindow(action.handle);
      case 'quitApp':
        return quitApp(action.appId, action.name);
      case 'setting':
        return openPage(action.id);
      case 'file':
        return openPath(action.path);
      case 'reveal':
        return reveal(action.path);
      case 'copyPath':
        return copyPath(action.path);
      case 'preview':
        return togglePreview();
      case 'bind':
        return editBinding(action.target, action.label);
    }
  }

  async function accept() {
    await perform(lineup.on('enter'));
  }

  async function shiftEnter() {
    await perform(lineup.on('shift+enter'));
  }

  function chooseAt(index: number) {
    lineup.select(index);
    void accept();
  }

  // Shift+Space on a file (or Preview in its actions) opens a look at it beside the results;
  // it follows the selection until closed. On a Mac it's Quick Look instead.
  const previewOpen = ref(false);
  const inputRowEl = ref<HTMLElement | null>(null);
  const statsEl = ref<HTMLElement | null>(null);
  const previewBounds = ref({ top: 0, bottom: 0 });
  const previewShown = computed(
    () => previewOpen.value && view.value === 'root' && selectedItem.value?.kind === 'file'
  );
  const previewStyle = computed(() => ({
    top: `${previewBounds.value.top}px`,
    bottom: `${previewBounds.value.bottom}px`,
  }));

  function measurePreview() {
    const bar = root.value;
    const input = inputRowEl.value;
    if (!bar || !input) return;
    const footer = statsEl.value;
    previewBounds.value = {
      top: input.offsetTop + input.offsetHeight,
      bottom: footer ? bar.clientHeight - footer.offsetTop : 0,
    };
  }

  function togglePreview() {
    const path = selectedItem.value?.kind === 'file' ? selectedItem.value.path : undefined;
    if (!path) return;
    if (isMac) {
      void quickLook(path).catch((error) => (notice.value = errorMessage(error)));
      return;
    }
    previewOpen.value = !previewOpen.value;
    if (previewOpen.value) void nextTick(measurePreview);
  }

  /** A file result dragged out of the bar drops into the other app as that file. */
  function dragRow(index: number) {
    const row = items.value[index];
    if (row?.kind !== 'file' || !row.path) return;
    void dragOut({ path: row.path }).catch((error) => (notice.value = errorMessage(error)));
  }

  /** Clears the text, scope, selection and message once something has opened. */
  function clearAfterOpen() {
    query.value = '';
    scope.value = null;
    lineup.select(-1);
    notice.value = null;
  }

  /** Waits on an open: the bar clears when it worked, and says why when it didn't. */
  async function opening(request: Promise<unknown>) {
    try {
      await request;
      clearAfterOpen();
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  async function switchTo(handle: number) {
    await opening(windowFocus(handle));
  }

  /** Closing asks the window, so the app can still offer to save; the list catches up. */
  async function closeWindow(handle: number) {
    try {
      await windowClose(handle);
      notice.value = 'Asked the window to close';
      later(scheduleSuggest, 400);
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  async function quitApp(appId: string, name: string) {
    try {
      await appQuit(appId);
      notice.value = `Asked ${name} to quit`;
      later(scheduleSuggest, 400);
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  /**
   * Opens an app; a running one is switched to unless `newWindow` asks for another, and
   * `privateWindow` opens a browser in its private window.
   */
  async function launch(appId: string, newWindow = false, privateWindow = false) {
    await opening(launchApp(appId, newWindow, privateWindow));
  }

  async function openPage(settingId: string) {
    await opening(openSetting(settingId));
  }

  async function openPath(path: string) {
    await opening(openFile(path));
  }

  async function reveal(path: string) {
    await opening(revealFile(path));
  }

  async function copyPath(path: string) {
    try {
      await navigator.clipboard.writeText(path);
      notice.value = 'Copied the path';
    } catch {
      notice.value = "Couldn't copy the path";
    }
  }

  /** Does what Enter would with `text`; `interpret` off searches it as it is. */
  async function run(text: string, interpret: boolean) {
    try {
      const outcome = await dispatch(text, interpret);
      if (outcome.kind !== 'empty') {
        clearAfterOpen();
        return;
      }
      notice.value = null;
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  const {
    phase: voicePhase,
    level: voiceLevel,
    modelReady: voiceReady,
    hint: voiceHint,
    onKey: voiceKey,
    matchesShortcut: voiceShortcutKey,
  } = useVoice({
    query,
    scope,
    view,
    notice,
    lineup,
    lastTyped,
    typedText,
    shortcut: () => snapshot.value?.voice?.shortcut ?? 'ctrl+alt+space',
    redact: voiceRedact,
    emojiOpen: () => emojiOpen.value,
    pressEnter: () => {
      const event = new KeyboardEvent('keydown', {
        key: 'Enter',
        bubbles: true,
        cancelable: true,
      });
      if (emojiOpen.value) {
        if (!emojiGrid.value) return false;
        emojiGrid.value.onKey(event);
        return true;
      }
      if (view.value === 'root') return false;
      const current = viewShowing();
      if (!current) return false;
      current.onKey(event);
      return true;
    },
    accept,
    googleAiMode: shiftEnter,
    close: closeFromRoot,
    reset: resetForSummon,
    clear: clearAfterOpen,
    onListen: () => {
      movable.value = false;
    },
  });

  const queryPlaceholder = computed(() => {
    if (voicePhase.value !== 'idle' && !query.value) return 'Listening…';
    if (scope.value) return `Search ${scope.value.name.toLowerCase()}`;
    return 'Search or open an app';
  });
</script>

<template>
  <div
    ref="root"
    class="bar"
    :class="{ moving: movable, previewing: previewShown }"
    role="dialog"
    aria-label="Zephyr"
    @mousedown.capture="dragWithCtrl"
    @contextmenu.prevent
  >
    <span
      v-if="capturing"
      class="capture-dot"
      v-tip="`Recording · ${isMac ? '⌃R' : 'Ctrl+R'} stops`"
    />
    <DeviceCard v-if="devicesWaiting.length" :device="devicesWaiting[0]" @answer="answerDevice" />
    <ShellView
      v-if="visited.shell"
      v-show="shellMode"
      ref="shellView"
      :initial-query="shellQuery"
      :settings="snapshot?.shell ?? null"
      @exit="leave"
    />
    <TypingView
      v-if="visited.typing"
      v-show="typingMode"
      ref="typingView"
      :bests="snapshot?.typingBests ?? []"
      @exit="leave"
    />
    <ResourcesView
      v-if="view === 'resources'"
      ref="resourcesView"
      @exit="leave"
      @search="searchFromResources"
      @network="openView('network')"
      :initial-filter="resourcesFilter"
    />
    <SoundView
      v-if="view === 'sound'"
      ref="soundView"
      :class="{ grow: soundGrown }"
      :track="playingNow"
      :position-ms="media.positionMs.value"
      @exit="((soundGrown = false), leave())"
      @media="media.press"
      @focus-media="media.focus()"
    />
    <SoundDrawer v-if="volumeShown" :shown="volumeShown" @open="openSound" @hold="holdVolume" />
    <NetworkView
      v-if="view === 'network'"
      ref="networkView"
      :last-speed="snapshot?.lastSpeed ?? null"
      @exit="leave"
    />
    <ClipboardView
      v-if="clipMode"
      ref="clipView"
      :initial-query="clipQuery"
      @exit="leave"
      @picked="leave"
    />
    <template v-if="view === 'root'">
      <div ref="inputRowEl" class="input-row">
        <span
          v-if="voicePhase !== 'idle'"
          class="voice-pill"
          :style="{ '--level': voiceLevel }"
          aria-hidden="true"
        >
          <svg viewBox="0 0 24 24" v-html="GLYPHS.mic" />
        </span>
        <svg v-else class="mark" viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="11" cy="11" r="6.5" />
          <path d="M16 16.5 20 20.5" />
        </svg>
        <span v-if="scope" class="chip scope-label">{{ scope.name }}</span>
        <div class="query-wrap">
          <span ref="queryMeasureEl" class="query measure" aria-hidden="true">{{ query }}</span>
          <!-- The typed text is invisible here; it only pushes the completion into place. -->
          <span v-if="ghost" class="query ghost" aria-hidden="true"
            ><span ref="queryGhostEl" class="ghost-body"
              ><span class="ghost-typed">{{ query }}</span
              >{{ ghost }}</span
            ></span
          >
          <textarea
            ref="inputEl"
            v-model="query"
            class="query"
            rows="1"
            role="combobox"
            aria-multiline="false"
            aria-autocomplete="both"
            :aria-controls="actionsOpen ? 'actions' : 'results'"
            :aria-expanded="items.length > 0"
            :aria-activedescendant="
              actionsOpen
                ? `actions-${actionIndex}`
                : selected >= 0
                  ? `result-${selected}`
                  : undefined
            "
            :placeholder="queryPlaceholder"
            spellcheck="false"
            autocomplete="off"
            autocapitalize="off"
            @keydown="onQueryKeydown"
            @beforeinput="onQueryBeforeInput"
            @paste="onQueryPaste"
            @input="trackCaret"
            @scroll="syncQueryGhost"
            @keyup="trackCaret"
            @click="trackCaret"
            @select="trackCaret"
          />
        </div>
        <span v-if="voicePhase !== 'idle'" class="voice-status">
          <span v-if="!voiceReady" class="voice-loading">Loading speech model…</span>
          <span v-if="voiceHint" class="voice-hint">{{ voiceHint }}</span>
        </span>
        <!-- With Ctrl held the bar can be dragged. -->
        <span v-if="movable" class="move-hint">
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <path d="M12 3v18M3 12h18M12 3 9.5 5.5M12 3l2.5 2.5M12 21l-2.5-2.5M12 21l2.5-2.5" />
            <path d="M3 12l2.5-2.5M3 12l2.5 2.5M21 12l-2.5-2.5M21 12l-2.5 2.5" />
          </svg>
          Drag to move
        </span>
        <button
          v-if="updateReady"
          v-tip="`Zephyr ${updateReady} is ready\nClick to restart and update`"
          type="button"
          class="bar-update"
          @mousedown.prevent
          @click="installUpdate"
        >
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <path d="M12 16V5M7.5 9.5 12 5l4.5 4.5M6 19h12" />
          </svg>
          Update
        </button>
        <button
          type="button"
          class="bar-settings"
          v-tip="`Zephyr settings (${isMac ? '⌘S' : 'Ctrl+S'})`"
          aria-label="Zephyr settings"
          @mousedown.prevent
          @click="openSettings"
        >
          <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.gear" />
        </button>
      </div>

      <p v-if="loadError || notice || updateCheck" class="notice">
        {{ loadError || notice || updateCheck }}
      </p>

      <div class="bar-body">
        <EmojiGrid
          v-if="emojiOpen"
          ref="emojiGrid"
          :query="emojiQuery"
          :skin="snapshot?.emojiSkin ?? 0"
          :recents="snapshot?.emojiRecents"
          @notice="notice = $event"
        />
        <template v-else>
          <ColorCard v-if="colorCard" :color="colorCard" @format="pickFormat" @shade="pickShade" />
          <WeatherCard
            v-if="cardForecast"
            :forecast="cardForecast"
            :hour="cardHour"
            @open="openForecast"
            @hour="pickHour"
          />
          <TickerCard
            v-else-if="cardQuote"
            :quote="cardQuote"
            :range="quoteRange"
            @open="openQuote"
            @range="pickRange"
          />
          <ActionMenu
            v-if="actionsOpen"
            id="actions"
            :actions="actions"
            :index="actionIndex"
            @run="menu.run"
            @hover="menu.hover"
            @fit="menu.shown.value = $event"
          />

          <ResultList
            v-else-if="items.length"
            :groups="sections"
            :selected="selected"
            :numbered="showNumbers ? RUN_KEY : ''"
            @choose="chooseAt"
            @hover="hover"
            @drag="dragRow"
            @fit="lineup.fit"
          >
            <template #card="{ row, selected: chosen }">
              <PortCard
                v-if="row.kind === 'portCard'"
                :row="row"
                :selected="chosen"
                :confirm="portConfirmText"
              />
              <NetworkCard
                v-else
                :row="row"
                :selected="chosen"
                :summary="netSummary"
                :last-speed="snapshot?.lastSpeed ?? null"
              />
            </template>
          </ResultList>
        </template>
      </div>

      <!-- After the list's v-if chain, which it must not join. -->
      <FilePreviewPane
        v-if="previewShown && !emojiOpen && selectedItem?.path"
        :path="selectedItem.path"
        :name="selectedItem.label"
        :icon="selectedItem.icon"
        :style="previewStyle"
      />

      <!-- What's playing at the left, then a running focus session, then the meters (a click
           opens System Resources); the next meeting, then the weather at the right. -->
      <footer
        v-if="
          !emojiOpen &&
          ((statsShown && meters) || forecast || playingNow || focusNow || calendarChip)
        "
        ref="statsEl"
        class="stats"
        :class="{ playing: playingNow, focusing: focusNow }"
        :data-fit="footerLevel > 0 ? footerLevel : undefined"
        aria-label="System"
        @mousedown.prevent
      >
        <template v-if="playingNow">
          <NowPlayingStrip
            :track="playingNow"
            :position-ms="media.positionMs.value"
            @toggle="media.press('toggle')"
            @next="media.press('next')"
            @previous="media.press('previous')"
            @focus="media.focus()"
          />
          <span
            v-if="focusNow || (statsShown && meters)"
            class="stats-divider"
            aria-hidden="true"
          />
        </template>
        <FocusStrip
          v-if="focusNow"
          :label="focusNow.label"
          :seconds="focusNow.seconds"
          :ends-at="focusNow.at"
          :now="timerNow"
        />
        <span v-if="focusNow && statsShown && meters" class="stats-divider" aria-hidden="true" />
        <span
          v-if="statsShown && meters"
          class="meters"
          role="button"
          aria-label="Open System Resources"
          @click="openView('resources')"
        >
          <span v-tip="`CPU ${meters.cpu}\nClick for System Resources`" class="stat">
            <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.cpu" />
            <span class="meter" aria-hidden="true">
              <span
                class="meter-fill"
                :class="{ hot: meters.cpuHot }"
                :style="{ transform: `scaleX(${meters.cpuScale})` }"
              />
            </span>
            <span class="stat-value">{{ meters.cpu }}</span>
          </span>
          <span
            v-if="meters.gpu"
            v-tip="`${meters.gpuTitle}\nClick for System Resources`"
            class="stat"
          >
            <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.gpu" />
            <span class="meter" aria-hidden="true">
              <span
                class="meter-fill"
                :class="{ hot: meters.gpuHot }"
                :style="{ transform: `scaleX(${meters.gpuScale})` }"
              />
            </span>
            <span class="stat-value">{{ meters.gpu }}</span>
          </span>
          <span v-tip="`${meters.memoryTitle}\nClick for System Resources`" class="stat">
            <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.memory" />
            <span class="meter" aria-hidden="true">
              <span class="meter-fill" :style="{ transform: `scaleX(${meters.memoryScale})` }" />
            </span>
            <span class="stat-value">{{ meters.memory }}</span>
          </span>
          <span v-if="meters.diskLow" v-tip="meters.diskTitle" class="stat stat-low">
            <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.drive" />
            {{ meters.disk }}
          </span>
        </span>
        <span
          v-if="netAlert"
          v-tip="
            netAlert.kind === 'offline'
              ? 'No route to the internet\nClick for Network'
              : netAlert.kind === 'drop'
                ? 'The internet stopped answering\nClick for Network'
                : 'Much slower than usual\nClick for Network'
          "
          class="net-alert"
          :class="netAlert.kind"
          role="button"
          aria-label="Open Network"
          @click="openView('network')"
        >
          <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.updown" />
          {{ netAlertText }}
        </span>
        <button
          v-if="calendarChip"
          v-tip="'Calendar'"
          type="button"
          class="cal-chip"
          @mousedown.prevent
          @click.stop="showCalendar"
        >
          <span class="cal-chip-title">{{ calendarChip.title }}</span>
          <span class="cal-chip-when">{{ calendarChip.when }}</span>
        </button>
        <FooterWeather v-if="forecast" :forecast="forecast" @open="showWeather" />
      </footer>
    </template>
  </div>
</template>

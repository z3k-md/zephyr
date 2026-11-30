import { getCurrentScope, onScopeDispose } from 'vue';
import { listen as subscribe } from '@tauri-apps/api/event';
import { describe, logToFile } from './log';
import type {
  Agenda,
  ClipCycleDone,
  ClipCycleShown,
  DictateDonePayload,
  DictateLevelPayload,
  DictatePartialPayload,
  DictateStatePayload,
  Forecast,
  NowPlaying,
  Snapshot,
  SpeedProgress,
  SystemStats,
  UpdateStatus,
  VoiceErrorPayload,
  VoiceFinalPayload,
  VoiceLevelPayload,
  VoiceStatePayload,
  VoiceStatus,
  VoiceTextPayload,
  VolumeShown,
} from './types';

// Every event the app sends its windows goes through here, as every command goes through
// api.ts. The names are the ones Rust emits; ipcNames.test.js fails when the two sides differ.

/** Each event's name and what it carries: null where it carries nothing. */
export interface Events {
  /** The settings after any change to them. */
  'state-changed': Snapshot;
  /** A bug capture started (true) or stopped. */
  'capture-state': boolean;
  /** Windows: Alt+Space while a shortcut is being recorded, which the page never sees as a key. */
  'alt-space': { ctrl: boolean; shift: boolean; meta: boolean };

  /** The bar was summoned. */
  'bar-shown': null;
  /** The bar was summoned while it was already up. */
  'bar-focus': null;
  'bar-hidden': null;
  /** The apps are found, so the bar's first list can be drawn again. */
  'bar-redraw': null;
  /** Text to type into the bar (a zephyr:// link, a picked color), or why it was refused. */
  'bar-input': { query: string; notice: string | null };
  /** A hotkey for a view or a scoped search: which one to open. */
  'bar-open': string;
  /** The clipboard shortcut: the bar opens on clipboard history. */
  'clipboard-shown': null;
  /** Readings for the bar's footer, twice a second while it shows. */
  stats: SystemStats;
  /** A volume key with the bar up: the keys' target and every level. */
  'sound-key': VolumeShown;
  /** The volume overlay was clicked: the Sound view, with this key picked. */
  'sound-open': string | null;
  /** The version of an update put off with Later, or null once there is none. */
  'update-waiting': string | null;

  /** The agenda after a refresh. */
  calendar: Agenda;
  /** What's playing after it changed; null when nothing is. */
  nowplaying: NowPlaying | null;
  /** A new forecast; null when there's no place to show weather for any more. */
  weather: Forecast | null;
  /** A running speed test's reading. */
  'speed-test': SpeedProgress;

  'voice-state': VoiceStatePayload;
  'voice-level': VoiceLevelPayload;
  'voice-partial': VoiceTextPayload;
  'voice-final': VoiceFinalPayload;
  'voice-error': VoiceErrorPayload;
  /** The speech model's download, as it goes. */
  'voice-download': VoiceStatus;

  'dictate-state': DictateStatePayload;
  'dictate-level': DictateLevelPayload;
  'dictate-partial': DictatePartialPayload;
  'dictate-done': DictateDonePayload;
  'dictate-hidden': null;

  'clipcycle-show': ClipCycleShown;
  'clipcycle-done': ClipCycleDone;
  'clipcycle-cancel': null;

  /** Where the dragged bar would land, in physical pixels; null when it wouldn't snap. */
  'grid-preview': { x: number; y: number; width: number; height: number } | null;
  /** The volume overlay's target and levels after a volume key. */
  'osd-show': VolumeShown;
  /** The color picker's window is up with a new screenshot. */
  'picker-shown': null;
  /** A note window's close button. */
  'note-close': null;
  /** Settings was opened: the section to show, or '' for the first one. */
  'settings-shown': string;
  /** The bar asked Settings to edit a shortcut. */
  'binding-pending': null;
  /** The update card's download, countdown, install or failure. */
  'update-status': UpdateStatus;
}

export type EventName = keyof Events;

type Handler<K extends EventName> = (payload: Events[K]) => void;

/** A subscription the caller ends. */
export interface Listening {
  /** Resolves once the app is sending the event here. A failure is logged, not thrown. */
  ready: Promise<void>;
  /** Ends it. Before `ready` too: nothing more is handled, and the subscription is dropped
   *  as soon as it exists. */
  stop(): void;
}

/**
 * Calls `handler` with each `name` event until `stop()`. For the page itself and stores that
 * live as long as it does; a view uses `useEvent`.
 */
export function listen<K extends EventName>(name: K, handler: Handler<K>): Listening {
  let stopped = false;
  let unlisten: (() => void) | null = null;
  const ready = subscribe<Events[K]>(name, (event) => {
    if (!stopped) handler(event.payload);
  }).then(
    (off) => {
      if (stopped) off();
      else unlisten = off;
    },
    (error: unknown) => logToFile('warn', `listening for ${name} failed: ${describe(error)}`)
  );
  return {
    ready,
    stop() {
      stopped = true;
      unlisten?.();
      unlisten = null;
    },
  };
}

/**
 * Calls `handler` with each `name` event until the view that asked unmounts, whether or not
 * the subscription was ready by then. Call it in a view's setup or at the start of a mount
 * hook, before any await. Resolves once the app is sending the event here.
 */
export function useEvent<K extends EventName>(name: K, handler: Handler<K>): Promise<void> {
  if (!getCurrentScope()) {
    throw new Error(`useEvent('${name}') was called outside a view's setup`);
  }
  const listening = listen(name, handler);
  onScopeDispose(listening.stop);
  return listening.ready;
}

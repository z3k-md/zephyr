import { computed, ref, shallowRef, watch, type ComputedRef, type Ref, type ShallowRef } from 'vue';
import { errorMessage } from '../api';
import { loadSnapshot, snapshot, takeReply } from '../snapshot';
import type { Snapshot } from '../types';

// How a settings window saves a change. Every save goes through here: it is sent in its turn,
// its result becomes the window's settings, a refusal is put into words, and the view is told
// when to hold its controls.
//
// A window's saves go out one at a time, in the order they were made, and each is built on
// the ones before it, so two edits made close together never overwrite each other.
//
// A save's result arrives twice, in either order: as the command's reply, and as the event
// the app sends every window. Whichever gets here first is taken, and the other changes
// nothing.

/** Asks the app to save a change, given the settings to build it on, and answers with the
 *  app's reply. It may answer with the settings it was given when there is nothing to change. */
type Send = (settings: Snapshot) => Promise<Snapshot>;

/** A page, or one control with its own error line, that saves settings. */
export interface Saves {
  /** True from when one of its saves is asked for until its last one is answered, so the view
   *  can hold its controls. */
  readonly busy: ComputedRef<boolean>;
  /** Why its last save was refused; null again once one goes through. The view can put a
   *  message of its own here too. */
  readonly error: Ref<string | null>;
  /**
   * Saves one change. `send` is called when its turn comes, with the settings as every save
   * before it left them. Resolves true once the new settings are in, and false when the app
   * refused, with why in `error`. Never rejects.
   */
  save(send: Send): Promise<boolean>;
  /**
   * A value saved whole that can be edited again before the last edit is saved. `read` picks
   * the saved one out of the settings, and `send` saves a new one.
   */
  draft<T>(read: (settings: Snapshot | null) => T, send: (next: T) => Promise<Snapshot>): Draft<T>;
}

export interface Draft<T> {
  /** The last one sent until it is saved or refused, then the saved one. Edits build on it,
   *  so an edit still carries the one before it, even one the app goes on to refuse. */
  readonly value: ComputedRef<T>;
  /** Saves `next` in its turn. Resolves as `Saves.save` does. */
  save(next: T): Promise<boolean>;
}

interface Options {
  /** Its saves don't wait for the window's other saves, nor they for its. For a save that
   *  waits on the person, such as Windows asking for permission. */
  apart?: boolean;
}

type Turns = <T>(task: () => Promise<T>) => Promise<T>;

/** Runs each task once the ones asked for before it are done, whether or not they worked. */
function turns(): Turns {
  let last: Promise<unknown> = Promise.resolve();
  return (task) => {
    const mine = last.then(task);
    last = mine.catch(() => undefined);
    return mine;
  };
}

const windowTurns = turns();

const went = ref(0);
/** How many saves have gone through in this window, whichever page made them. A view watches
 *  it to clear a notice that a save going through makes out of date. */
export const saved: Readonly<Ref<number>> = went;

// The settings that arrived while each save was out. They are never edited in place, so they
// are kept as they are and only read when a reply needs comparing.
const out = new Set<Snapshot[]>();
watch(
  snapshot,
  (arrived) => {
    if (arrived) for (const seen of out) seen.push(arrived);
  },
  { flush: 'sync' }
);

function same(one: Snapshot, other: Snapshot): boolean {
  return JSON.stringify(one) === JSON.stringify(other);
}

/**
 * Sends one change and takes the reply as the window's settings, unless the same settings
 * arrived as the event while it was out. Then they are in already, or something newer that
 * followed them is, and the reply is older than what the window has.
 */
async function sendOne(send: Send): Promise<void> {
  const settings = snapshot.value ?? (await loadSnapshot());
  const arrived: Snapshot[] = [];
  out.add(arrived);
  try {
    const reply = await send(settings);
    if (reply === settings) return;
    if (!arrived.some((seen) => same(seen, reply))) takeReply(reply);
  } finally {
    out.delete(arrived);
  }
}

/** A place to save settings from, with its own `busy` and `error`. */
export function saves(options: Options = {}): Saves {
  const inTurn = options.apart ? turns() : windowTurns;
  const waiting = ref(0);
  const error = ref<string | null>(null);

  async function save(send: Send): Promise<boolean> {
    waiting.value += 1;
    try {
      await inTurn(() => sendOne(send));
      error.value = null;
      went.value += 1;
      return true;
    } catch (refused) {
      error.value = errorMessage(refused);
      return false;
    } finally {
      waiting.value -= 1;
    }
  }

  function draft<T>(
    read: (settings: Snapshot | null) => T,
    send: (next: T) => Promise<Snapshot>
  ): Draft<T> {
    // In a box, so a value that is itself null still counts as sent.
    const sent: ShallowRef<{ value: T } | null> = shallowRef(null);
    return {
      value: computed(() => (sent.value ? sent.value.value : read(snapshot.value))),
      async save(next) {
        const mine = { value: next };
        sent.value = mine;
        const through = await save(() => send(next));
        if (sent.value === mine) sent.value = null;
        return through;
      },
    };
  }

  return { busy: computed(() => waiting.value > 0), error, save, draft };
}

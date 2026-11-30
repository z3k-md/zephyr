import { getCurrentScope, onScopeDispose, shallowRef, type ShallowRef } from 'vue';
import { listen, type EventName, type Events, type Listening } from './events';

// The current value of something the app owns: fetched with a command, then kept current
// from the event the app sends when it changes. The order is always the same. It listens
// first, then fetches, and an event that arrives while the fetch is out wins, because the
// fetch's reply is already older.

export interface Live<T, Reply extends T | null = T | null> {
  /** Null until the first event or the fetch's reply, and for as long as a failed fetch has
   *  no event after it. Replaced whole on every change, never edited in place. */
  readonly current: ShallowRef<T | null>;
  /** Listens, then fetches. Only the first call does; the rest get its promise. Resolves to
   *  the value once the reply is in, and rejects with the fetch's error, which leaves the
   *  value as it was and the events still arriving. */
  load(): Promise<T | Reply>;
  /** Stops following the events. */
  stop(): void;
}

interface Options<T> {
  /** What an event's value becomes, given the one it replaces. */
  merge?: (next: T, before: T | null) => T;
}

/**
 * A live value the caller starts with `load()` and ends with `stop()`. For stores that live
 * as long as the page does; a view uses `useLive`.
 */
export function live<K extends EventName, Reply extends Events[K] | null>(
  name: K,
  fetch: () => Promise<Reply>,
  options: Options<Events[K]> = {}
): Live<Events[K], Reply> {
  const current: ShallowRef<Events[K] | null> = shallowRef(null);
  let events = 0;
  let listening: Listening | null = null;
  let stopped = false;
  let loading: Promise<Events[K] | Reply> | null = null;

  async function load(): Promise<Events[K] | Reply> {
    listening = listen(name, (next) => {
      events += 1;
      current.value = options.merge ? options.merge(next, current.value) : next;
    });
    await listening.ready;
    const before = events;
    const reply = await fetch();
    // An event beat the reply, so the value is that event's.
    if (events !== before) return current.value as Events[K];
    if (!stopped) current.value = reply;
    return reply;
  }

  return {
    current,
    load: () => (loading ??= load()),
    stop() {
      stopped = true;
      listening?.stop();
    },
  };
}

/**
 * A live value for a view or a use* function: it starts now and stops when the view
 * unmounts. Call it in setup. A fetch that fails is already logged by api.ts.
 */
export function useLive<K extends EventName>(
  name: K,
  fetch: () => Promise<Events[K] | null>,
  options?: Options<Events[K]>
): ShallowRef<Events[K] | null> {
  if (!getCurrentScope()) {
    throw new Error(`useLive('${name}') was called outside a view's setup`);
  }
  const value = live(name, fetch, options);
  onScopeDispose(value.stop);
  void value.load().catch(() => undefined);
  return value.current;
}

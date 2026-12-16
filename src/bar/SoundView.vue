<script setup lang="ts">
  import { computed, onMounted, onUnmounted, ref } from 'vue';
  import { vTip } from '../tip';
  import { usePoll } from '../poll';
  import KeyHints from '../components/KeyHints.vue';
  import BackButton from './BackButton.vue';
  import RowIcon from './RowIcon.vue';
  import SpeakerIcon from './SpeakerIcon.vue';
  import NowPlayingStrip from './NowPlayingStrip.vue';
  import ActionMenu from '../components/ActionMenu.vue';
  import { GLYPHS } from './glyphs';
  import { MENU_HINTS, useActionMenu, type MenuAction } from '../components/actionMenu';
  import {
    errorMessage,
    soundAddChannel,
    soundAssign,
    soundRemoveChannel,
    soundSetDevice,
    soundShiftChannel,
    soundSnapshot,
  } from '../api';
  import { STEP, percent, useMixer } from './mixer';
  import type { MediaControl, NowPlaying, Sound, SoundApp, SoundChannel } from '../types';

  // The Sound view: a mixing desk of channels, fixed slots that keep their place and their
  // digit (and someday a knob) whatever is playing. Master is the output device; each other
  // channel is a set of apps, and Other takes the rest. Left and right pick a channel, up and
  // down move it, 1–9 jump to one. Enter picks up the channel's apps: then the arrows or a
  // digit carry the app picked to another channel, and N gives it a channel of its own. With
  // the mouse, faders drag, the wheel turns them, and an app drags onto another channel.
  defineProps<{ track: NowPlaying | null; positionMs: number | null }>();
  const emit = defineEmits<{ exit: []; media: [MediaControl]; focusMedia: [] }>();

  const DESK_HINTS = [
    { keys: 'left', label: '' },
    { keys: 'right', label: 'channel' },
    { keys: 'up', label: 'level' },
    { keys: '1–9', label: 'jump' },
    { keys: 'enter', label: 'apps' },
    { keys: 'm', label: 'mute' },
    { keys: 'mod+k', label: 'actions' },
  ];
  const APP_HINTS = [
    { keys: 'up', label: 'app' },
    { keys: 'left', label: '' },
    { keys: 'right', label: 'move' },
    { keys: '1–9', label: 'move to' },
    { keys: 'n', label: 'new channel' },
    { keys: 'esc', label: 'done' },
  ];
  /** Fast enough for the meters to move with the sound. */
  const POLL_MS = 120;
  const BIG_STEP = 0.1;
  /** How far the pointer goes before a press on an app becomes a drag. */
  const DRAG_PX = 4;
  /** The drop target that makes a new channel. */
  const NEW_CHANNEL = '+new';
  /** One per digit (mixer.rs MAX_CHANNELS). */
  const MAX_CHANNELS = 9;

  const sound = ref<Sound | null>(null);
  const loaded = ref(false);
  const notice = ref<string | null>(null);
  const selected = ref(0);
  /** The app picked up with Enter or a click, ready to move: its key. */
  const picked = ref<string | null>(null);
  /** An app being dragged, and the channel under the pointer. */
  const drag = ref<{ app: string; over: string | null } | null>(null);
  /** A channel asked for by key (from the drawer or Alt+Mute), picked once they load. */
  const wanted = ref<string | null>(null);
  const live = ref(false);
  const { withHeld, nudge, toggleMute, slide, wheel } = useMixer(
    (message) => (notice.value = message)
  );
  const menu = useActionMenu(() => actions.value);
  const { open: actionsOpen, index: actionIndex } = menu;

  const poll = usePoll(tick, POLL_MS, live);
  onMounted(start);
  onUnmounted(stop);

  /** Refreshes while the bar shows; the bar stops it when it hides. */
  function start() {
    if (!live.value) live.value = true;
    else poll.restart();
  }

  function stop() {
    live.value = false;
  }

  async function tick() {
    try {
      sound.value = await soundSnapshot();
    } catch (error) {
      notice.value = errorMessage(error);
    }
    loaded.value = true;
    if (wanted.value) select(wanted.value);
    if (picked.value && !sound.value?.apps.some((app) => app.key === picked.value)) {
      picked.value = null;
    }
  }

  /** Picks the channel `key`, now or once the channels load. */
  function select(key: string) {
    const at = channels.value.findIndex((channel) => channel.key === key);
    if (at >= 0) {
      selected.value = at;
      wanted.value = null;
    } else {
      wanted.value = key;
    }
  }

  const channels = computed<SoundChannel[]>(() => withHeld(sound.value?.channels ?? []));
  const current = computed(
    () => channels.value[Math.min(selected.value, channels.value.length - 1)] ?? null
  );
  const pickedApp = computed(
    () => sound.value?.apps.find((app) => app.key === picked.value) ?? null
  );
  const canAdd = computed(() => channels.value.length < MAX_CHANNELS);

  function appsIn(key: string): SoundApp[] {
    return sound.value?.apps.filter((app) => app.channel === key) ?? [];
  }

  /** Where apps can go: every channel but master. */
  const homes = computed(() => channels.value.filter((channel) => channel.kind !== 'master'));

  /** A change to the channels: saved, then shown once the next refresh has it. */
  async function change(work: () => Promise<unknown>) {
    try {
      await work();
      poll.restart();
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  /** Moves `app` to channel `to`, showing it there at once. */
  function moveApp(app: SoundApp, to: string) {
    if (to === app.channel || to === 'master') return;
    const now = sound.value;
    if (now) {
      sound.value = {
        ...now,
        apps: now.apps.map((item) => (item.key === app.key ? { ...item, channel: to } : item)),
      };
    }
    select(to);
    void change(() => soundAssign(app.key, to));
  }

  function newChannel(app: SoundApp) {
    if (!canAdd.value) {
      notice.value = `${MAX_CHANNELS} channels is the most there can be`;
      return;
    }
    picked.value = null;
    void change(async () => {
      await soundAddChannel(app.key, app.name);
      await tick();
      // The new channel sits just before Other.
      selected.value = Math.max(0, channels.value.length - 2);
    });
  }

  function removeChannel(channel: SoundChannel) {
    selected.value = Math.max(0, selected.value - 1);
    void change(() => soundRemoveChannel(channel.key));
  }

  function shiftChannel(channel: SoundChannel, by: number) {
    const to = selected.value + by;
    if (to < 0 || to >= channels.value.length) return;
    selected.value = to;
    void change(() => soundShiftChannel(channel.key, by));
  }

  async function useDevice(id: string) {
    if (id === sound.value?.device?.id) return;
    try {
      await soundSetDevice(id);
      poll.restart();
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  /** Tab: the next output device (Shift+Tab, the one before). */
  function cycleDevice(back: boolean) {
    const now = sound.value;
    if (!now || now.devices.length < 2) return;
    const at = now.devices.findIndex((device) => device.id === now.device?.id);
    const next = (at + (back ? -1 : 1) + now.devices.length) % now.devices.length;
    void useDevice(now.devices[next].id);
  }

  function fader(channel: SoundChannel, index: number, event: PointerEvent) {
    selected.value = index;
    slide(channel, event, undefined, true);
  }

  /** A press on an app: a click picks it up, a drag carries it to another channel. */
  function pressApp(app: SoundApp, event: PointerEvent) {
    const chip = event.currentTarget as HTMLElement;
    const fromX = event.clientX;
    const fromY = event.clientY;
    chip.setPointerCapture(event.pointerId);
    const onMove = (move: PointerEvent) => {
      if (!drag.value && Math.hypot(move.clientX - fromX, move.clientY - fromY) < DRAG_PX) return;
      const under = document.elementFromPoint(move.clientX, move.clientY);
      const strip = under?.closest<HTMLElement>('[data-channel]');
      drag.value = { app: app.key, over: strip?.dataset.channel ?? null };
    };
    const onUp = () => {
      chip.removeEventListener('pointermove', onMove);
      chip.removeEventListener('pointerup', onUp);
      chip.removeEventListener('pointercancel', onUp);
      const done = drag.value;
      drag.value = null;
      if (!done) {
        picked.value = picked.value === app.key ? null : app.key;
        select(app.channel);
      } else if (done.over === NEW_CHANNEL) newChannel(app);
      else if (done.over) moveApp(app, done.over);
    };
    chip.addEventListener('pointermove', onMove);
    chip.addEventListener('pointerup', onUp);
    chip.addEventListener('pointercancel', onUp);
  }

  const actions = computed<MenuAction[]>(() => {
    const list: MenuAction[] = [];
    const app = pickedApp.value;
    if (app) {
      list.push({ label: `New channel for ${app.name}`, keys: 'n', run: () => newChannel(app) });
      for (const channel of homes.value) {
        if (channel.key === app.channel) continue;
        list.push({
          label: `Move ${app.name} to ${channel.name}`,
          run: () => moveApp(app, channel.key),
        });
      }
    }
    const channel = current.value;
    if (channel) {
      list.push({
        label: channel.muted ? `Unmute ${channel.name}` : `Mute ${channel.name}`,
        keys: 'm',
        run: () => toggleMute(channel),
      });
      if (selected.value > 0)
        list.push({
          label: `Move ${channel.name} left`,
          keys: 'alt+left',
          run: () => shiftChannel(channel, -1),
        });
      if (selected.value < channels.value.length - 1)
        list.push({
          label: `Move ${channel.name} right`,
          keys: 'alt+right',
          run: () => shiftChannel(channel, 1),
        });
      if (channel.kind === 'apps')
        list.push({
          label: `Remove the ${channel.name} channel`,
          run: () => removeChannel(channel),
        });
    }
    for (const device of sound.value?.devices ?? []) {
      if (device.id === sound.value?.device?.id) continue;
      list.push({ label: `Play through ${device.name}`, run: () => useDevice(device.id) });
    }
    return list;
  });

  /** 1–9, with or without Shift (which turns them into symbols): the channel's index. */
  function digit(event: KeyboardEvent): number | null {
    const match = /^Digit([1-9])$/.exec(event.code) ?? /^([1-9])$/.exec(event.key);
    if (!match) return null;
    const at = Number(match[1]) - 1;
    return at < channels.value.length ? at : null;
  }

  /** Keys while an app is picked up: they move it. */
  function onAppKey(event: KeyboardEvent, app: SoundApp): boolean {
    if (event.key === 'Escape' || event.key === 'Enter') {
      picked.value = null;
      return true;
    }
    if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      const list = appsIn(app.channel);
      const at = list.findIndex((item) => item.key === app.key);
      const next = (at + (event.key === 'ArrowDown' ? 1 : -1) + list.length) % list.length;
      picked.value = list[next]?.key ?? app.key;
      return true;
    }
    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      const list = homes.value;
      const at = list.findIndex((channel) => channel.key === app.channel);
      const next = at + (event.key === 'ArrowRight' ? 1 : -1);
      if (next >= 0 && next < list.length) moveApp(app, list[next].key);
      return true;
    }
    if (event.key === 'n' || event.key === 'N') {
      if (!event.repeat) newChannel(app);
      return true;
    }
    const at = digit(event);
    if (at !== null) {
      moveApp(app, channels.value[at].key);
      return true;
    }
    return false;
  }

  /** Called by the bar for every key while the Sound view shows. */
  function onKey(event: KeyboardEvent) {
    if (menu.onKey(event)) return;
    const modifier = event.metaKey || event.ctrlKey;
    const app = pickedApp.value;
    if (app && !modifier && !event.altKey && onAppKey(event, app)) {
      event.preventDefault();
      return;
    }
    if (event.key === 'Escape' || (event.key === 'Backspace' && !event.repeat)) {
      event.preventDefault();
      if (notice.value) notice.value = null;
      else emit('exit');
      return;
    }
    if (event.key === 'Tab') {
      event.preventDefault();
      if (!event.repeat) cycleDevice(event.shiftKey);
      return;
    }
    const channel = current.value;
    const count = channels.value.length;
    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      event.preventDefault();
      const by = event.key === 'ArrowRight' ? 1 : -1;
      if (event.altKey) {
        if (channel && !event.repeat) shiftChannel(channel, by);
      } else if (count) {
        selected.value = Math.min(count - 1, Math.max(0, selected.value + by));
      }
      return;
    }
    if (event.key === 'Home' || event.key === 'End') {
      event.preventDefault();
      selected.value = event.key === 'Home' ? 0 : Math.max(0, count - 1);
      return;
    }
    if (!channel) return;
    const size =
      event.key === 'PageUp' || event.key === 'PageDown' || event.shiftKey ? BIG_STEP : STEP;
    if (['ArrowUp', 'PageUp'].includes(event.key)) {
      event.preventDefault();
      nudge(channel, size);
      return;
    }
    if (['ArrowDown', 'PageDown'].includes(event.key)) {
      event.preventDefault();
      nudge(channel, -size);
      return;
    }
    if (modifier || event.altKey) return;
    if (event.key === 'm' || event.key === 'M' || event.key === ' ') {
      event.preventDefault();
      if (!event.repeat) toggleMute(channel);
      return;
    }
    if (event.key === 'Enter') {
      event.preventDefault();
      picked.value = appsIn(channel.key)[0]?.key ?? null;
      return;
    }
    const at = digit(event);
    if (at !== null) {
      event.preventDefault();
      selected.value = at;
    }
  }

  defineExpose({ onKey, start, stop, select });
</script>

<template>
  <div class="sound">
    <div class="input-row">
      <BackButton @back="emit('exit')" />
      <span class="chip scope-label">Sound</span>
      <span class="net-title">{{ sound?.device?.name ?? '' }}</span>
      <span class="res-live" :class="{ on: live && !!sound }" aria-hidden="true" />
    </div>

    <div v-if="track" class="sound-now" @mousedown.prevent>
      <NowPlayingStrip
        :track="track"
        :position-ms="positionMs"
        @toggle="emit('media', 'toggle')"
        @next="emit('media', 'next')"
        @previous="emit('media', 'previous')"
        @focus="emit('focusMedia')"
      />
    </div>

    <p v-if="notice" class="notice">{{ notice }}</p>

    <ActionMenu
      v-if="actionsOpen"
      id="sound-actions"
      class="res-actions"
      :actions="actions"
      :index="actionIndex"
      @run="menu.run"
      @hover="menu.hover"
      @fit="menu.shown.value = $event"
    />

    <p v-else-if="loaded && !sound" class="sound-empty">
      Per-app volume isn't available on this computer yet.
    </p>

    <div
      v-else
      class="desk"
      :class="{ dragging: !!drag }"
      role="listbox"
      aria-label="Channels"
      aria-orientation="horizontal"
      @mousedown.prevent
    >
      <div
        v-for="(channel, index) in channels"
        :key="channel.key"
        class="strip"
        :class="{
          selected: index === selected,
          muted: channel.muted,
          idle: !channel.open,
          master: channel.kind === 'master',
          over: drag?.over === channel.key && channel.kind !== 'master',
        }"
        :data-channel="channel.key"
        role="option"
        :aria-selected="index === selected"
        :aria-label="`${index + 1}, ${channel.name}, ${channel.muted ? 'muted' : `${percent(channel.volume)}%`}`"
        @mousemove="selected = index"
        @wheel="wheel(channel, $event)"
      >
        <div class="strip-head">
          <SpeakerIcon
            v-if="channel.kind === 'master'"
            :volume="channel.volume"
            :muted="channel.muted"
          />
          <RowIcon v-else :icon="channel.icon" :label="channel.name" :size="20" />
          <span class="strip-name">{{ channel.name }}</span>
        </div>

        <span
          class="fader"
          role="slider"
          aria-orientation="vertical"
          :aria-valuenow="percent(channel.volume)"
          aria-valuemin="0"
          aria-valuemax="100"
          v-tip="channel.open ? '' : 'Nothing in it is open'"
          @pointerdown.prevent="fader(channel, index, $event)"
        >
          <span class="fader-track">
            <span
              class="fader-peak"
              :style="{ height: `${percent(channel.muted ? 0 : channel.peak)}%` }"
            />
          </span>
          <span class="fader-fill" :style="{ height: `${percent(channel.volume)}%` }" />
          <span class="fader-knob" :style="{ bottom: `${percent(channel.volume)}%` }" />
        </span>

        <span class="strip-pct">{{ channel.open ? `${percent(channel.volume)}%` : '—' }}</span>
        <div class="strip-foot">
          <kbd class="strip-num">{{ index + 1 }}</kbd>
          <button
            type="button"
            class="sound-mute"
            :class="{ on: channel.muted }"
            :aria-label="channel.muted ? `Unmute ${channel.name}` : `Mute ${channel.name}`"
            v-tip="channel.muted ? 'Unmute (M)' : 'Mute (M)'"
            @click="toggleMute(channel)"
          >
            <svg
              viewBox="0 0 24 24"
              aria-hidden="true"
              v-html="channel.muted ? GLYPHS.speakerMuted : GLYPHS.speaker"
            />
          </button>
        </div>

        <div class="strip-apps">
          <template v-if="channel.kind === 'master'">
            <button
              v-for="device in sound?.devices ?? []"
              :key="device.id"
              type="button"
              class="sound-device"
              :class="{ on: device.id === sound?.device?.id }"
              v-tip="device.detail"
              @click="useDevice(device.id)"
            >
              {{ device.name }}
            </button>
          </template>
          <template v-else>
            <button
              v-for="app in appsIn(channel.key)"
              :key="app.key"
              type="button"
              class="app-chip"
              :class="{
                picked: app.key === picked,
                playing: app.active && app.peak > 0.001,
                held: drag?.app === app.key,
              }"
              v-tip="app.name"
              @pointerdown.prevent="pressApp(app, $event)"
            >
              <RowIcon :icon="app.icon" :label="app.name" :size="16" />
              <span>{{ app.name }}</span>
            </button>
            <span v-if="!appsIn(channel.key).length" class="strip-empty">
              {{ channel.kind === 'rest' ? 'Everything else' : 'Not open' }}
            </span>
          </template>
        </div>
      </div>

      <div
        v-if="drag && canAdd"
        class="strip strip-new"
        :class="{ over: drag.over === NEW_CHANNEL }"
        :data-channel="NEW_CHANNEL"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true" v-html="GLYPHS.plus" />
        <span>New channel</span>
      </div>
    </div>

    <footer class="footer">
      <KeyHints :hints="actionsOpen ? MENU_HINTS : pickedApp ? APP_HINTS : DESK_HINTS" />
    </footer>
  </div>
</template>

<script setup lang="ts">
  import './osd.css';
  import { computed, onMounted, ref, watch } from 'vue';
  import { useEvent } from '../events';
  import RowIcon from '../components/RowIcon.vue';
  import { STEP, useMixer } from '../bar/mixer';
  import SpeakerIcon from '../components/SpeakerIcon.vue';
  import masterSpeaker from './master-speaker.png';
  import { osdHold, osdOpenSound, osdWheel } from '../api';
  import type { VolumeShown } from '../types';

  // The volume overlay, at the screen's corner while the bar is closed: the keys' target as
  // its icon, a slider and its level, as Maestro drew it. Tab (Shift+Tab back) or Alt+volume
  // steps through the channels. Rust shows and hides the window, and keeps it up while the
  // pointer is on it; the wheel over it or a drag along its slider moves the level, a click
  // on the icon mutes, and a click anywhere else opens the Sound view on the target.

  const shown = ref<VolumeShown | null>(null);
  /** Bumped when the overlay comes back after hiding, so the fade-in plays then and not on
   *  every press while it's up. */
  const pulse = ref(0);
  /** Rust hides the window this long after the last press (volume_keys.rs SHOWN_FOR). */
  const SHOWN_FOR_MS = 1600;
  let lastShown = 0;

  onMounted(() => {
    document.documentElement.classList.add('osd-page');
    void useEvent('osd-show', (next) => {
      const now = performance.now();
      if (now - lastShown > SHOWN_FOR_MS) pulse.value += 1;
      lastShown = now;
      shown.value = next;
    });
  });

  // A level set here shows until the next press brings the system's.
  const { held, withHeld, toggleMute, slide } = useMixer(() => {}, Infinity);
  watch(shown, () => (held.value = {}));

  const target = computed(() => {
    const now = shown.value;
    return now ? (withHeld(now.levels).find((level) => level.key === now.key) ?? null) : null;
  });
  const percent = computed(() => Math.round((target.value?.volume ?? 0) * 100));

  function wheel(event: WheelEvent) {
    event.preventDefault();
    void osdWheel(event.deltaY < 0 ? STEP : -STEP);
  }
</script>

<template>
  <div
    v-if="target"
    :key="pulse"
    class="osd"
    :class="{ muted: target.muted }"
    role="status"
    :aria-label="`${target.name} ${target.muted ? 'muted' : `${percent}%`}`"
    @wheel="wheel"
    @pointerenter="osdHold(true)"
    @pointerleave="osdHold(false)"
    @mousedown.prevent
    @click="osdOpenSound(target.key)"
  >
    <button
      type="button"
      class="osd-source"
      :aria-label="target.muted ? `Unmute ${target.name}` : `Mute ${target.name}`"
      @click.stop="toggleMute(target)"
    >
      <img
        v-if="target.key === 'master'"
        class="osd-master"
        :src="masterSpeaker"
        alt=""
        draggable="false"
      />
      <RowIcon v-else :key="target.key" :icon="target.icon" :label="target.name" :size="24" />
      <SpeakerIcon :volume="target.volume" :muted="target.muted" :size="18" />
    </button>
    <div
      class="osd-slider"
      role="slider"
      :aria-valuenow="percent"
      aria-valuemin="0"
      aria-valuemax="100"
      @pointerdown.prevent="slide(target, $event)"
      @click.stop
    >
      <span class="osd-track" />
      <span class="osd-fill" :style="{ width: `${percent}%` }" />
      <span class="osd-knob" :style="{ left: `${percent}%` }" />
    </div>
    <span class="osd-value">{{ percent }}</span>
  </div>
</template>

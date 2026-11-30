<script setup lang="ts">
  import { computed } from 'vue';
  import { saveInstantStartup, saveSettings } from '../api';
  import type { Snapshot } from '../types';
  import InfoTip from '../components/InfoTip.vue';
  import { saves } from './saves';

  // Run at boot, as one choice: off, on, or (Windows) high-priority, which starts from a
  // Task Scheduler task instead of the startup list Windows holds back for a few seconds
  // after sign-in. Defender quarantined Zephyr for that task once, so it says so.
  const props = defineProps<{ snapshot: Snapshot }>();

  type Mode = 'off' | 'on' | 'fast';
  const isWindows = navigator.userAgent.includes('Windows');
  const OPTIONS: { id: Mode; label: string }[] = [
    { id: 'off', label: 'Off' },
    { id: 'on', label: 'On' },
    ...(isWindows ? [{ id: 'fast' as const, label: 'High-priority' }] : []),
  ];
  const CAVEAT =
    'High-priority starts Zephyr from a scheduled task so it’s ready sooner. Windows ' +
    'Defender or other antivirus may flag it; if it does, add an exception for Zephyr.';

  const { busy, error, save } = saves();
  const mode = computed<Mode>(() => {
    if (!props.snapshot.launchAtStartup) return 'off';
    return isWindows && props.snapshot.instantStartup ? 'fast' : 'on';
  });

  function choose(next: Mode) {
    if (next === mode.value || busy.value) return;
    // Up to two commands, saved as one change: startup on or off, which goes with the summon
    // shortcut as it is by then, and on Windows which way it starts.
    void save(async (settings) => {
      let saved = settings;
      const boot = next !== 'off';
      if (boot !== saved.launchAtStartup) {
        saved = await saveSettings(saved.summonShortcut, boot);
      }
      const fast = next === 'fast';
      if (isWindows && fast !== saved.instantStartup) {
        saved = await saveInstantStartup(fast);
      }
      return saved;
    });
  }
</script>

<template>
  <div class="boot-choice">
    <div class="segments" role="radiogroup" aria-label="Run at boot">
      <button
        v-for="option in OPTIONS"
        :key="option.id"
        type="button"
        role="radio"
        class="segment"
        :class="{ chosen: mode === option.id }"
        :aria-checked="mode === option.id"
        :disabled="busy"
        @click="choose(option.id)"
      >
        {{ option.label }}
      </button>
    </div>
    <InfoTip v-if="isWindows" :text="CAVEAT" />
    <p v-if="error" class="notice">{{ error }}</p>
  </div>
</template>

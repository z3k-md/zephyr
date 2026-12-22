<script setup lang="ts">
  import InfoTip from '../components/InfoTip.vue';
  import type { HelperSwitch } from './helperSwitch';

  // A Windows helper's checkbox, its line, and the way to set it up again (see helperSwitch.ts).
  // `disabled` is the window's other saves holding it.
  defineProps<{ helper: HelperSwitch; label: string; tip: string; disabled: boolean }>();
</script>

<template>
  <label class="check">
    <input
      type="checkbox"
      :checked="helper.on.value"
      :disabled="disabled || helper.busy.value"
      @change="helper.toggle()"
    />
    {{ label }}
    <InfoTip :text="tip" />
  </label>
  <p class="hint-text">{{ helper.line.value }}</p>
  <button
    v-if="helper.on.value && helper.stale.value"
    type="button"
    :disabled="helper.busy.value"
    @click="helper.set(true)"
  >
    Set up again
  </button>
</template>

<script setup lang="ts">
  import './dictate.css';
  import { nextTick, ref, watch } from 'vue';
  import { GLYPHS } from '../bar/glyphs';
  import { isMac } from '../keys';
  import { usePill } from './dictate';

  // Rust creates the window and never lets it take focus. This page only paints what the
  // hold's events say, and is cleared while the window is hidden.

  document.documentElement.classList.add('dictate-page');

  const { outcome, live, level, transcript: shown, standing, hint } = usePill(isMac);
  const lines = ref<HTMLElement | null>(null);
  /** Older words have scrolled up out of the pill. */
  const scrolled = ref(false);

  // The pill grows with the words up to its cap, then keeps the newest in view.
  watch(shown, async () => {
    await nextTick();
    const el = lines.value;
    if (!el) {
      scrolled.value = false;
      return;
    }
    el.scrollTop = el.scrollHeight;
    scrolled.value = el.scrollTop > 0;
  });
</script>

<template>
  <div v-if="outcome" class="pill done" role="status">
    <span class="mic" aria-hidden="true">
      <svg viewBox="0 0 24 24" v-html="GLYPHS.mic" />
    </span>
    <p class="outcome">{{ outcome }}</p>
  </div>
  <div v-else-if="live" class="pill" role="status">
    <span class="mic" :style="{ '--level': level }" aria-hidden="true">
      <svg viewBox="0 0 24 24" v-html="GLYPHS.mic" />
    </span>
    <span class="body">
      <span v-if="standing" class="lines">
        <span class="line placeholder">{{ standing.text }}</span>
        <span v-if="standing.note" class="line note">{{ standing.note }}</span>
      </span>
      <span v-else ref="lines" class="lines transcript" :class="{ faded: scrolled }">{{
        shown
      }}</span>
      <span v-if="hint" class="hint">{{ hint }}</span>
    </span>
  </div>
</template>

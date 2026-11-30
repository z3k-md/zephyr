<script setup lang="ts">
  import './dictate.css';
  import { computed, nextTick, onMounted, ref, watch } from 'vue';
  import { GLYPHS } from '../bar/glyphs';
  import { useEvent } from '../events';
  import { isMac } from '../keys';
  import type { DictateStatePayload } from '../types';
  import {
    dictateHint,
    listeningCopy,
    outcomeMessage,
    smoothLevel,
    transcriptText,
  } from './dictate';

  // Rust creates the window and never lets it take focus. This page only paints the
  // events it emits, and clears itself the next time listening starts.

  document.documentElement.classList.add('dictate-page');

  const phase = ref<DictateStatePayload['state']>('idle');
  const latched = ref(false);
  const modelReady = ref(true);
  const level = ref(0);
  const text = ref('');
  const outcome = ref<string | null>(null);
  /** Stays up through idle so an empty or cancelled hold doesn't flash a new frame. */
  const session = ref(false);
  const lines = ref<HTMLElement | null>(null);
  /** Older words have scrolled up out of the pill. */
  const scrolled = ref(false);

  onMounted(() => {
    void useEvent('dictate-state', (next) => {
      // A repeat of `listening` is the model becoming ready mid-hold, not a new one.
      if (next.state === 'listening') {
        outcome.value = null;
        if (phase.value !== 'listening') {
          text.value = '';
          level.value = 0;
        }
      }
      if (next.state !== 'idle') session.value = true;
      phase.value = next.state;
      latched.value = next.latched;
      modelReady.value = next.modelReady;
      if (next.state !== 'listening') level.value = 0;
    });
    void useEvent('dictate-level', (heard) => {
      if (phase.value !== 'listening') return;
      level.value = smoothLevel(level.value, heard.level);
    });
    void useEvent('dictate-partial', (partial) => {
      if (phase.value === 'idle') return;
      text.value = partial.text ?? '';
    });
    void useEvent('dictate-done', (done) => {
      const message = outcomeMessage(done.outcome, done.message);
      if (message != null) outcome.value = message;
    });
    // Cleared while hidden, so the next show doesn't flash the last result.
    void useEvent('dictate-hidden', () => {
      session.value = false;
      outcome.value = null;
      text.value = '';
      level.value = 0;
      phase.value = 'idle';
    });
  });

  const shown = computed(() => transcriptText(text.value));
  const hint = computed(() => dictateHint(phase.value, latched.value, isMac));
  const standing = computed(() => (shown.value ? null : listeningCopy(modelReady.value)));
  const live = computed(() => outcome.value == null && session.value);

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

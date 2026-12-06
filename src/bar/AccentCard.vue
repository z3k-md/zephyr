<script setup lang="ts">
  import KeyHints from '../components/KeyHints.vue';
  import { ACCENT_KEYS, type AccentCardModel } from './useAccentCard';

  // The accent card over the results: a letter's variants in a lowercase and an uppercase
  // row, each with how to type it, and the name and code point of the one picked. A digit
  // copies from the chosen row, which is the only one numbered.
  defineProps<{ accents: AccentCardModel }>();
  defineEmits<{ copy: [index: number, row: number] }>();
</script>

<template>
  <section class="accent-card" aria-label="Accented letters" @mousedown.prevent>
    <ol
      v-for="(tiles, row) in accents.rows"
      :key="row"
      class="accent-row"
      :class="{ on: row === accents.row }"
    >
      <li v-for="(tile, index) in tiles" :key="tile.char">
        <button
          type="button"
          class="accent-tile"
          :class="{ on: row === accents.row && index === accents.index }"
          :aria-label="`Copy ${tile.char}`"
          @click="$emit('copy', index, row)"
        >
          <span v-if="row === accents.row && ACCENT_KEYS[index]" class="accent-key">{{
            ACCENT_KEYS[index]
          }}</span>
          <span class="accent-char">{{ tile.char }}</span>
          <code>{{ tile.code }}</code>
        </button>
      </li>
    </ol>
    <div class="accent-foot">
      <span class="accent-detail">{{ accents.detail }}</span>
      <KeyHints
        :hints="[
          { keys: '1–9', label: 'Copy' },
          { keys: 'tab', label: 'Next' },
          { keys: 'up', label: 'Case' },
        ]"
      />
    </div>
  </section>
</template>

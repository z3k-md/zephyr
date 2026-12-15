<script setup lang="ts">
  import { computed, useId } from 'vue';
  import { sparkline, type Reading } from './resourceHistory';

  const props = defineProps<{ points: Reading[]; ceiling?: number }>();
  const id = useId();
  const paths = computed(() => sparkline(props.points, props.ceiling));
</script>

<template>
  <svg class="res-spark" viewBox="0 0 120 28" preserveAspectRatio="none" aria-hidden="true">
    <defs>
      <linearGradient :id="id" x1="0" x2="0" y1="0" y2="1">
        <stop stop-color="currentColor" stop-opacity=".34" />
        <stop offset="1" stop-color="currentColor" stop-opacity=".03" />
      </linearGradient>
    </defs>
    <path :fill="`url(#${id})`" :d="paths.area" />
    <path class="line" :d="paths.line" />
  </svg>
</template>

<script setup lang="ts">
  import { computed } from 'vue';
  import { withBase } from 'vitepress';
  import { data } from '../features.data';

  const props = defineProps<{ group?: string; status?: string; gaps?: boolean }>();
  const features = computed(() =>
    data.filter((feature) => {
      if (props.status) return feature.status === props.status;
      if (!['shipped', 'partial'].includes(feature.status)) return false;
      return props.gaps ? feature.gaps.length : feature.group === props.group;
    })
  );
</script>

<template>
  <div class="feature-list">
    <a v-for="feature in features" :key="feature.url" :href="withBase(feature.url)">
      <strong>{{ feature.title }}</strong>
      <span>{{ gaps ? feature.gaps.join(' · ') : feature.summary }}</span>
    </a>
    <p v-if="!features.length">No features are listed here right now.</p>
  </div>
</template>

<style scoped>
  .feature-list a {
    display: grid;
    position: relative;
    gap: 3px;
    padding: 16px 28px 16px 0;
    border-bottom: 1px solid var(--vp-c-divider);
    color: var(--vp-c-text-1);
    text-decoration: none;
    line-height: 1.5;
  }
  .feature-list a::after {
    content: '→';
    position: absolute;
    right: 4px;
    top: 16px;
    transition: transform 160ms;
  }
  .feature-list a:hover,
  .feature-list a:focus-visible {
    color: var(--vp-c-brand-1);
  }
  .feature-list a:hover::after {
    transform: translateX(4px);
  }
  .feature-list span {
    color: var(--vp-c-text-2);
    font-size: 0.9375rem;
    font-weight: 400;
  }
</style>

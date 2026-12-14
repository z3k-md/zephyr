<script setup lang="ts">
  import { useData } from 'vitepress';

  const { frontmatter, page } = useData();
  const names: Record<string, string> = {
    guide: 'Getting started',
    contributing: 'Contributing',
    bar: 'Bar and search',
    utilities: 'Utilities',
    account: 'Account',
    windows: 'Windows',
    macos: 'macOS',
    linux: 'Linux',
  };
  const statuses: Record<string, string> = {
    partial: 'Partially available',
    planned: 'Planned',
    'in-progress': 'In progress',
  };
</script>

<template>
  <div class="article-meta">
    <span class="section-name">{{
      names[frontmatter.group ?? page.relativePath.split('/')[0]] ?? 'Zephyr'
    }}</span>
    <strong v-if="statuses[frontmatter.status]">{{ statuses[frontmatter.status] }}</strong>
    <span v-if="frontmatter.platforms">{{
      frontmatter.platforms.map((platform: string) => names[platform]).join(' & ')
    }}</span>
    <a
      v-if="frontmatter.since"
      :href="`https://github.com/z3k-md/zephyr/releases/tag/v${frontmatter.since}`"
      >Since v{{ frontmatter.since }}</a
    >
  </div>
</template>

<script setup lang="ts">
  import { useData, withBase } from 'vitepress';
  const { frontmatter } = useData();
</script>

<template>
  <aside v-if="frontmatter.gaps?.length" class="limitations">
    <strong>Not available yet</strong>
    <ul>
      <li v-for="gap in frontmatter.gaps" :key="gap">{{ gap }}</li>
    </ul>
    <a :href="withBase('/roadmap')">View the roadmap →</a>
  </aside>
</template>

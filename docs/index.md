---
layout: home
pageClass: landing
title: Zephyr
titleTemplate: App launcher and web search for Windows and macOS
head:
  - [meta, { property: 'og:title', content: 'Zephyr — One search to rule them all.' }]
  - [meta, { property: 'og:type', content: 'website' }]
  - [meta, { property: 'og:url', content: 'https://zephyr.zee.md/' }]
  - [meta, { property: 'og:image', content: 'https://zephyr.zee.md/zephyr-preview.png' }]
  - [
      meta,
      {
        property: 'og:image:alt',
        content: 'Zephyr matching Figma, Firefox, and File Explorer for “fi”.',
      },
    ]
  - [meta, { name: 'twitter:card', content: 'summary_large_image' }]
markdownStyles: false
search: false
---

<script setup>
import Landing from './.vitepress/theme/Landing.vue'
</script>

<Landing />

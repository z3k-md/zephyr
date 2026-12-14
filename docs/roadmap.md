---
title: Roadmap
summary: Explore planned features and see what’s still missing from the tools you use today.
---

<script setup>
import FeatureList from './.vitepress/theme/FeatureList.vue'
import { data } from './.vitepress/features.data'
</script>

We haven’t set release dates for this work. If a feature behaves differently from its [documentation](/features), [report a bug on GitHub](https://github.com/z3k-md/zephyr/issues).

<div v-if="data.some(feature => feature.status === 'in-progress')">

## In progress

<FeatureList status="in-progress" />

</div>

## Planned

<FeatureList status="planned" />

## Current limitations {#missing-from-shipped-features}

Each entry lists what you can’t do yet. Select a feature to see what’s available.

<FeatureList gaps />

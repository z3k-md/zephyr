<script setup lang="ts">
  import { defineAsyncComponent } from 'vue';

  // Each window loads only its own view: Settings never pulls in the bar or the notes
  // editor, which made it slow to open.
  const params = new URLSearchParams(window.location.search);
  const view = params.get('view');

  // Keep each import in its own loader. Combining conditional imports inside one
  // callback lets the production bundler attach only the last branch's CSS preload.
  const pages = {
    grid: () => import('./grid/GridView.vue'),
    osd: () => import('./osd/OsdView.vue'),
    clipcycle: () => import('./clipcycle/ClipCycleView.vue'),
    dictate: () => import('./dictate/DictateView.vue'),
    picker: () => import('./picker/PickerView.vue'),
    update: () => import('./update/UpdateView.vue'),
    notes: () => import('./notes/NotesView.vue'),
    onboarding: () => import('./onboarding/OnboardingView.vue'),
    settings: () => import('./settings/SettingsView.vue'),
    bar: () => import('./bar/BarView.vue'),
  };
  const loader =
    view && Object.prototype.hasOwnProperty.call(pages, view)
      ? pages[view as keyof typeof pages]
      : pages.bar;
  const Page = defineAsyncComponent(loader);
</script>

<template>
  <Page />
</template>

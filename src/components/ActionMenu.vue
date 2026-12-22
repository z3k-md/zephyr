<script setup lang="ts" generic="A extends MenuAction">
  import type { Ref } from 'vue';
  import Keys from './Keys.vue';
  import { vFit } from '../fit';
  import type { MenuAction } from './actionMenu';

  // The ⌘K menu's list (see actionMenu.ts), driving the `menu` useActionMenu made. Each
  // row's id is `${id}-${index}`, for the search box's aria-activedescendant.
  defineProps<{
    id: string;
    actions: A[];
    menu: {
      index: Ref<number>;
      shown: Ref<number>;
      run: (action: A) => void;
      hover: (index: number) => void;
    };
  }>();
</script>

<template>
  <ul
    :id="id"
    v-fit="(count: number) => (menu.shown.value = count)"
    class="results actions"
    role="listbox"
    aria-label="Actions"
  >
    <li
      v-for="(action, at) in actions"
      :id="`${id}-${at}`"
      :key="action.label"
      role="option"
      :aria-selected="at === menu.index.value"
      :aria-disabled="action.disabled ? true : undefined"
      class="item"
      :class="{ selected: at === menu.index.value }"
      @mousedown.prevent
      @click="menu.run(action)"
      @mousemove="menu.hover(at)"
    >
      <span class="label" :class="{ off: action.disabled }">{{ action.label }}</span>
      <span v-if="action.disabled" class="action-why">{{ action.disabled }}</span>
      <Keys v-else-if="action.keys" :keys="action.keys" />
    </li>
  </ul>
</template>

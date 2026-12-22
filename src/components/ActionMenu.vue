<script setup lang="ts" generic="A extends MenuAction">
  import Keys from './Keys.vue';
  import { vFit } from '../fit';
  import type { ActionMenu, MenuAction } from './actionMenu';

  // The ⌘K menu's list (see actionMenu.ts), driving the `menu` useActionMenu made. Each
  // row's id is `${id}-${index}`, for the search box's aria-activedescendant.
  defineProps<{ id: string; menu: ActionMenu<A> }>();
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
      v-for="(action, at) in menu.actions.value"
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

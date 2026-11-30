<script setup lang="ts">
  import { computed, nextTick, onMounted, ref } from 'vue';
  import { bindingFailures, saveBinding, takePendingBinding } from '../api';
  import { commandTargets, targetKind } from '../bar/rows';
  import { useEvent } from '../events';
  import { formatShortcut } from '../keys';
  import ShortcutRecorder from '../components/ShortcutRecorder.vue';
  import type { Binding, Snapshot } from '../types';
  import InfoTip from '../components/InfoTip.vue';
  import { saves } from './saves';

  // Settings › Shortcuts: a global hotkey and/or a typed alias for any command, app, bookmark
  // or settings page. Apps, bookmarks and pages are added from the bar (Ctrl+K, Set hotkey or
  // alias…); commands can be added here too.
  const props = defineProps<{ snapshot: Snapshot }>();
  // The page takes edits while one saves, and a refusal shows at the shortcut it was for.
  const { error: refusal, save: send } = saves();

  // Views, searches and commands, plus each launch group.
  const COMMANDS = computed(() => [
    ...commandTargets(),
    ...(props.snapshot.launchGroups ?? []).map((group) => ({
      target: `group:${group.id}`,
      label: group.name,
    })),
  ]);
  /** One the bar asked about that isn't saved yet. */
  const draft = ref<Binding | null>(null);
  const error = ref<{ target: string; message: string } | null>(null);
  const failures = ref<string[]>([]);
  const adding = ref('');

  const rows = computed<Binding[]>(() => {
    const saved = props.snapshot.bindings ?? [];
    const pending = draft.value;
    if (pending && !saved.some((binding) => binding.target === pending.target)) {
      return [pending, ...saved];
    }
    return saved;
  });

  function blank(target: string, label: string): Binding {
    return { target, label, hotkey: '', alias: '', direct: false };
  }

  async function takePending() {
    const pending = await takePendingBinding().catch(() => null);
    if (!pending) return;
    const saved = props.snapshot.bindings?.find((binding) => binding.target === pending.target);
    draft.value = saved ? null : blank(pending.target, pending.label);
    await nextTick();
    document
      .getElementById(`binding-${pending.target}`)
      ?.scrollIntoView({ block: 'center', behavior: 'smooth' });
  }

  async function refreshFailures() {
    failures.value = await bindingFailures().catch(() => []);
  }

  /** Saves a change to one shortcut, on top of what is saved for it when the save's turn
   *  comes, so two edits made close together both stay. */
  async function save(binding: Binding, change: Partial<Binding>) {
    const went = await send((settings) => {
      const saved = settings.bindings?.find((item) => item.target === binding.target);
      return saveBinding({ ...(saved ?? binding), ...change });
    });
    if (!went) {
      error.value = { target: binding.target, message: refusal.value ?? '' };
      return;
    }
    error.value = null;
    if (draft.value?.target === binding.target) draft.value = null;
    await refreshFailures();
  }

  function remove(binding: Binding) {
    if (draft.value?.target === binding.target) {
      draft.value = null;
      return;
    }
    void save(binding, { hotkey: '', alias: '' });
  }

  function add() {
    const command = COMMANDS.value.find((item) => item.target === adding.value);
    adding.value = '';
    if (!command) return;
    if (props.snapshot.bindings?.some((binding) => binding.target === command.target)) return;
    draft.value = blank(command.target, command.label);
  }

  onMounted(async () => {
    await useEvent('binding-pending', () => void takePending());
    await takePending();
    await refreshFailures();
  });
</script>

<template>
  <section id="section-shortcuts">
    <h2>
      Shortcuts
      <InfoTip
        text="A hotkey works from anywhere; an alias is typed in the bar. A command's alias then a space goes straight into that command, and a direct alias (for a symbol like =) fires as soon as it's typed. To add an app or bookmark, select it in the bar, press Ctrl+K and choose Set hotkey or alias."
      />
    </h2>

    <label class="field">
      <span>Add a command</span>
      <select v-model="adding" @change="add">
        <option value="" disabled>Choose a command…</option>
        <option v-for="command in COMMANDS" :key="command.target" :value="command.target">
          {{ command.label }}
        </option>
      </select>
    </label>

    <p v-if="!rows.length" class="hint-text">No shortcuts yet.</p>

    <div
      v-for="binding in rows"
      :id="`binding-${binding.target}`"
      :key="binding.target"
      class="binding"
    >
      <div class="binding-head">
        <strong>{{ binding.label }}</strong>
        <span class="hint-text">{{ targetKind(binding.target) }}</span>
        <button type="button" class="binding-remove" @click="remove(binding)">Remove</button>
      </div>
      <div class="binding-fields">
        <label class="field">
          <span>Hotkey</span>
          <span class="binding-hotkey">
            <ShortcutRecorder
              :keys="binding.hotkey"
              function-keys
              @record="save(binding, { hotkey: $event })"
              @invalid="error = { target: binding.target, message: $event }"
            />
            <button
              v-if="binding.hotkey"
              type="button"
              title="Clear the hotkey"
              @click="save(binding, { hotkey: '' })"
            >
              Clear
            </button>
          </span>
        </label>
        <label class="field">
          <span>Alias</span>
          <input
            :value="binding.alias"
            placeholder="None"
            spellcheck="false"
            autocomplete="off"
            @change="save(binding, { alias: ($event.target as HTMLInputElement).value })"
          />
        </label>
        <label class="check">
          <input
            type="checkbox"
            :checked="binding.direct"
            :disabled="!binding.alias"
            @change="save(binding, { direct: !binding.direct })"
          />
          Direct: fire as soon as the alias is typed
        </label>
      </div>
      <p v-if="failures.includes(binding.target)" class="notice">
        Another app already uses {{ formatShortcut(binding.hotkey) }}, so it does nothing right now.
        Pick another.
      </p>
      <p v-if="error?.target === binding.target" class="notice">{{ error.message }}</p>
    </div>
  </section>
</template>

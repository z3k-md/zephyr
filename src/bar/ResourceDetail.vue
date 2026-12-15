<script setup lang="ts">
  import { computed } from 'vue';
  import RowIcon from './RowIcon.vue';
  import ResourceSpark from './ResourceSpark.vue';
  import { vTip } from '../tip';
  import { ago, bytes, elapsed } from '../format';
  import { isMac } from '../keys';
  import type { ResourceDetail, ResourceRow } from '../types';

  // Show info (Shift+Space, or Enter on a process with no window): one row's CPU and memory
  // over the time Resources has been open, its facts, and what can be done to it.
  const props = defineProps<{ row: ResourceRow; detail: ResourceDetail | null }>();
  const emit = defineEmits<{
    switch: [];
    quit: [force: boolean];
    reveal: [];
    close: [];
  }>();

  const history = computed(() => props.detail?.history ?? []);
  const metrics = computed(() => [
    {
      label: 'CPU',
      className: 'tile-cpu',
      value: props.row.cpu === null ? '—' : `${props.row.cpu.toFixed(1)}%`,
      points: history.value.map(([age, value]) => ({ age, value })),
    },
    {
      label: 'Memory',
      className: 'tile-memory',
      value: props.row.memory === null ? '—' : bytes(props.row.memory),
      points: history.value.map(([age, , value]) => ({ age, value })),
    },
  ]);
  const path = computed(
    () => props.row.path || props.detail?.command || 'Path needs administrator rights'
  );

  const started = computed(() => {
    const at = props.detail?.started;
    if (!at) return '—';
    return ago(at);
  });

  const facts = computed(() => {
    const row = props.row;
    const detail = props.detail;
    return [
      ['Process ID', detail?.pid ? String(detail.pid) : row.pids.join(' ')],
      ['Parent', detail?.parent || '—'],
      ['User', row.user || '—'],
      ['Started', started.value],
      ['Read', detail ? bytes(detail.read) : '—'],
      ['Written', detail ? bytes(detail.written) : '—'],
    ];
  });

  const quitLabel = computed(() =>
    props.row.relaunch ? (isMac ? 'Relaunch' : 'Restart') : 'Quit'
  );
</script>

<template>
  <section class="res-detail" aria-label="Process details">
    <div class="res-detail-head">
      <RowIcon :icon="row.icon" :label="row.label" :size="32" />
      <div class="res-detail-title">
        <b v-tip="row.label">{{ row.label }}</b>
        <span v-tip="path">{{ path }}</span>
      </div>
      <button
        type="button"
        class="res-close"
        aria-label="Close inspector"
        @mousedown.prevent
        @click="emit('close')"
      >
        <svg width="15" height="15" viewBox="0 0 24 24" aria-hidden="true">
          <path d="m5 5 14 14M19 5 5 19" stroke="currentColor" stroke-width="2" />
        </svg>
      </button>
    </div>
    <div
      v-for="metric in metrics"
      :key="metric.label"
      class="res-detail-plot"
      :class="metric.className"
    >
      <div>
        <span>{{ metric.label }}</span
        ><b>{{ metric.value }}</b>
      </div>
      <ResourceSpark v-if="history.length > 1" :points="metric.points" />
    </div>
    <div v-if="history.length > 1" class="res-detail-time">
      <span>−{{ elapsed(history[0][0]) }}</span
      ><span>Now</span>
    </div>
    <div v-else class="res-detail-time">
      {{ row.locked ? 'Usage unavailable' : 'Waiting for samples…' }}
    </div>
    <dl class="res-detail-facts">
      <div v-for="[label, value] in facts" :key="label">
        <dt>{{ label }}</dt>
        <dd v-tip="value">{{ value }}</dd>
      </div>
    </dl>
    <div class="res-detail-actions">
      <button type="button" class="primary" @mousedown.prevent @click="emit('switch')">
        Switch to
      </button>
      <button type="button" @mousedown.prevent @click="emit('quit', false)">{{ quitLabel }}</button>
      <button
        type="button"
        :disabled="row.protected"
        :title="row.protected ? 'Keeps the system running' : undefined"
        @mousedown.prevent
        @click="emit('quit', true)"
      >
        Force quit
      </button>
      <button v-if="row.path" type="button" @mousedown.prevent @click="emit('reveal')">
        Show in {{ isMac ? 'Finder' : 'Explorer' }}
      </button>
    </div>
  </section>
</template>

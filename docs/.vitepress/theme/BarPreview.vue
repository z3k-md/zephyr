<script setup lang="ts">
  import { computed, ref } from 'vue';
  import { withBase } from 'vitepress';

  const examples = {
    Apps: {
      path: '/features/apps-and-windows',
      query: 'fi',
      action: 'Launch',
      rows: [
        ['figma', 'Figma', 'App'],
        ['firefox', 'Firefox', 'App'],
        ['explorer', 'File Explorer', 'App'],
      ],
    },
    'Web search': {
      path: '/guide/the-bar#type',
      query: 'tide times',
      action: 'Search',
      rows: [
        ['google', 'tide times', 'Google'],
        ['suggestion', 'tide times near me', 'Suggestion'],
        ['suggestion', 'tide times oregon', 'Suggestion'],
      ],
    },
    Files: {
      path: '/features/files',
      query: 'coast',
      action: 'Open',
      rows: [
        ['folder', 'Coast trip', 'Documents'],
        ['image', 'Pacific coast.jpg', 'Pictures'],
        ['pdf', 'Coastal trail map.pdf', 'Downloads'],
      ],
    },
    Accents: {
      path: '/features/accents',
      query: 'e accent',
      action: 'Copy',
    },
    Weather: {
      path: '/features/weather',
      query: 'weather',
      action: 'Full forecast',
    },
  } as const;
  const categories = ['Apps', 'Web search', 'Files', 'Utilities'] as const;
  const utilities = ['Accents', 'Weather'] as const;
  const category = ref<(typeof categories)[number]>('Apps');
  const utility = ref<(typeof utilities)[number]>('Accents');
  const active = computed(() => (category.value === 'Utilities' ? utility.value : category.value));
  const current = computed(() => examples[active.value]);
  const temperatures = [63, 65, 66, 68, 67, 65, 62, 60];
</script>

<template>
  <figure aria-label="Zephyr bar examples">
    <div class="bar" aria-live="polite" aria-atomic="true">
      <div class="query">
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="10" cy="10" r="7.5" />
          <path d="m16 16 5 5" />
        </svg>
        <span v-if="active === 'Files'" class="scope">Files</span>
        <span class="typed">{{ current.query }}</span>
        <div
          v-if="category === 'Utilities'"
          class="utilities"
          role="group"
          aria-label="Utility examples"
        >
          <button
            v-for="name in utilities"
            :key="name"
            type="button"
            :aria-pressed="utility === name"
            @click="utility = name"
          >
            {{ name }}
          </button>
        </div>
        <svg v-else class="gear" viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="12" cy="12" r="3.5" />
          <path
            d="m10 2-.8 2.5-2 .9-2.4-.9L2.4 9l2 1.9v2.2l-2 1.9 2.4 4.5 2.4-.9 2 .9L10 22h4l.8-2.5 2-.9 2.4.9 2.4-4.5-2-1.9v-2.2l2-1.9-2.4-4.5-2.4.9-2-.9L14 2z"
          />
        </svg>
      </div>
      <ul v-if="'rows' in current">
        <li v-for="([kind, label, detail], index) in current.rows" :key="label">
          <svg :class="kind" viewBox="0 0 24 24" aria-hidden="true">
            <g v-if="kind === 'folder'" stroke="none">
              <path fill="#418ce4" d="M1 6q0-2 2-2h6l3 3h9q2 0 2 2v9q0 2-2 2H3q-2 0-2-2z" />
              <rect x="1" y="9" width="22" height="11" rx="2" fill="#78caff" />
            </g>
            <g v-else-if="kind === 'image'" stroke="none">
              <rect x="1" y="2" width="22" height="20" rx="4" fill="#8f81ed" />
              <circle cx="16" cy="8" r="2.4" fill="#ffe0b5" />
              <path fill="#ede8ff" d="m3 18 6-9 5 6 3-3 4 6z" />
            </g>
            <g v-else-if="kind === 'pdf'" stroke="none">
              <path fill="#f16d71" d="M4 2h11l5 5v15H4z" />
              <path fill="#ffc3be" d="M15 2v6h5z" />
              <path stroke="white" d="M8 12h8m-8 4h6" />
            </g>
            <g v-else-if="kind === 'figma'" stroke="none">
              <path fill="#ff5936" d="M12 1H8.33a3.67 3.67 0 0 0 0 7.34H12z" />
              <path fill="#ff8a81" d="M12 1h3.67a3.67 3.67 0 0 1 0 7.34H12z" />
              <path fill="#b48aff" d="M12 8.33H8.33a3.67 3.67 0 0 0 0 7.34H12z" />
              <circle cx="15.67" cy="12" r="3.67" fill="#36caff" />
              <path fill="#22deb0" d="M12 15.66H8.33A3.67 3.67 0 1 0 12 19.33z" />
            </g>
            <g v-else-if="kind === 'firefox'" stroke="none">
              <circle cx="12" cy="12.5" r="10.5" fill="#ff6d28" />
              <circle cx="12" cy="13" r="7.5" fill="#9c5aff" />
              <path
                fill="#ffbb35"
                d="M4 4q1 2 3 2l3-2-1 4 3 2-3 1-2 2C3 12 2 8 4 4ZM13 0c-2 6 7 8 5 15q-2 5-8 5C26 23 25 5 13 0Z"
              />
              <path fill="#ff4c4c" d="M2 9q3 11 13 9 6-1 7-8c3 16-22 18-20-1" />
            </g>
            <g v-else-if="kind === 'explorer'" stroke="none">
              <path fill="#f4a234" d="M1 5q0-2 2-2h6l3 3h9q2 0 2 2v10H1z" />
              <rect x="1" y="8" width="22" height="12" rx="2" fill="#ffdb64" />
              <path fill="#4399ed" d="M6 15h12v6H6z" />
              <path fill="#184781" d="M9 15h6v2H9z" />
            </g>
            <g v-else-if="kind === 'google'" stroke-width="4" stroke-linecap="butt">
              <path stroke="#ea4335" d="M4 8a9 9 0 0 1 14-2.7" />
              <path stroke="#fbbc05" d="M4 16a9 9 0 0 1 0-8" />
              <path stroke="#34a853" d="M4 16a9 9 0 0 0 14 3" />
              <path stroke="#589bff" d="M17.8 19.1Q21 16.6 21 12h-9" />
            </g>
            <g v-else>
              <circle cx="10" cy="10" r="7" />
              <path d="m15 15 6 6" />
            </g>
          </svg>
          <span>{{ label }}</span
          ><small>{{ detail }}</small
          ><kbd v-if="!index">↵</kbd>
        </li>
      </ul>
      <div v-else-if="active === 'Accents'" class="accents">
        <div v-for="(row, rowIndex) in ['èéêëēĕėęě', 'ÈÉÊËĒĔĖĘĚ']" :key="row">
          <span v-for="(letter, index) in row" :key="letter">
            <small v-if="rowIndex === 0">{{ index + 1 }}</small
            >{{ letter }}
          </span>
        </div>
      </div>
      <div v-else class="forecast">
        <div class="now">
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <circle cx="12" cy="12" r="5" />
            <path d="M12 1v2m0 18v2M1 12h2m18 0h2M4 4l2 2m12 12 2 2M4 20l2-2M18 6l2-2" />
          </svg>
          <strong>62°F</strong> Sunny <span>Cannon Beach, OR</span>
        </div>
        <div class="hours">
          <span v-for="(temperature, index) in temperatures" :key="index">
            <small>{{ index + 1 }} pm</small>{{ temperature }}°
          </span>
        </div>
      </div>
      <div class="hint">
        <img :src="withBase('/zephyr.svg')" width="20" height="20" alt="" />
        <a :href="withBase(current.path)">{{ active }} guide →</a>
        <span>{{ current.action }} <kbd v-if="active === 'Weather'">Ctrl</kbd> <kbd>↵</kbd></span>
        <span class="secondary" v-if="category === 'Utilities'"
          >Next {{ active === 'Weather' ? 'hour' : 'letter' }} <kbd>Tab</kbd></span
        >
        <span class="secondary" v-else>Actions <kbd>Ctrl</kbd> <kbd>K</kbd></span>
      </div>
    </div>
    <figcaption>
      <button
        v-for="name in categories"
        :key="name"
        type="button"
        :aria-pressed="category === name"
        @click="category = name"
      >
        {{ name }}
      </button>
    </figcaption>
  </figure>
</template>

<style scoped>
  figure {
    max-width: 640px;
    margin: 0 auto;
  }
  .bar {
    --row-height: 46px;
    background: #1d1d31f5;
    color: #f9f8ff;
    border-radius: 20px;
    border: 1px solid #ffffff4a;
    box-shadow:
      0 25px 55px -10px #1917346b,
      0 6px 18px #211a4026,
      0 0 0 5px #ffffff30;
    text-align: left;
    font-weight: 460;
  }
  .query,
  li,
  .hint {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .query {
    height: 68px;
    padding: 0 22px;
    border-bottom: 1px solid #ffffff1c;
    font-size: 1.24rem;
  }
  .scope {
    font-size: 0.94rem;
    padding: 2px 10px;
    background: #494169;
    border-radius: 7px;
    color: #e0d6ff;
  }
  .typed {
    border-right: 2px solid #bba4ff;
    padding-right: 3px;
  }
  svg {
    width: 23px;
    height: 23px;
    fill: none;
    stroke: #bab9d3;
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
    flex-shrink: 0;
  }
  .gear {
    width: 19px;
    margin-left: auto;
  }
  ul,
  .accents,
  .forecast {
    padding: 10px;
  }
  li {
    height: var(--row-height);
    padding: 0 14px;
    font-size: 0.96rem;
  }
  .accents,
  .forecast {
    height: calc(3 * var(--row-height) + 20px);
    display: grid;
    grid-template-rows: 1fr 1fr;
    gap: 6px;
  }
  .accents div,
  .now,
  .hours {
    display: flex;
    gap: 6px;
  }
  .accents span,
  .hours span {
    flex: 1;
    display: grid;
    place-content: center;
    text-align: center;
    background: #ffffff0a;
    border-radius: 8px;
  }
  .accents span {
    font-size: 1.45rem;
    line-height: 1.25;
  }
  .now {
    align-items: center;
    padding: 0 12px;
    gap: 12px;
  }
  .now svg {
    stroke: #ffce74;
    width: 30px;
    height: 30px;
  }
  .now strong {
    font-size: 1.65rem;
  }
  .now span {
    margin-left: auto;
    color: #d9d4f2;
  }
  .accents small,
  .hours small {
    color: #c7c5dc;
    font-size: 0.75rem;
  }
  li:first-child,
  .accents div:first-child span:first-child {
    border-radius: 10px;
    background: #514581;
  }
  li small {
    font-size: 0.81rem;
    margin-left: auto;
    color: #bbb9d0;
  }
  li:first-child small {
    color: #e2dcf9;
  }
  li span,
  li small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  kbd {
    padding: 2px 5px;
    background: #ffffff14;
    border-radius: 4px;
    color: #efedff;
    font-size: 0.74rem;
  }
  .hint {
    padding: 11px 20px;
    border-top: 1px solid #ffffff1c;
    color: #c7c5dc;
    font-size: 0.79rem;
    gap: 8px;
  }
  .hint a {
    margin-right: auto;
  }
  .hint a:hover {
    color: white;
    text-decoration: underline;
  }
  .hint span {
    margin-left: 10px;
  }
  figcaption,
  .utilities {
    display: inline-flex;
    gap: 3px;
    border-radius: 24px;
    padding: 4px;
    color: white;
    font-size: 0.86rem;
    font-weight: 510;
  }
  figcaption {
    margin-top: 30px;
    background: #272746bd;
  }
  .utilities {
    margin-left: auto;
    background: #ffffff12;
    font-size: 0.78rem;
  }
  .utilities button {
    padding: 2px 10px;
  }
  button {
    padding: 5px 16px;
    border-radius: 20px;
    transition: background 160ms;
  }
  button:hover {
    background: #ffffff24;
  }
  button[aria-pressed='true'] {
    background: #f5f3ff;
    color: #27233e;
  }
  button:focus-visible,
  a:focus-visible {
    outline: 2px solid white;
    outline-offset: 2px;
  }
  @media (max-width: 34rem) {
    .bar {
      --row-height: 42px;
    }
    .hint .secondary,
    li kbd {
      display: none;
    }
    .query {
      height: 54px;
      font-size: 1.06rem;
      padding: 0 15px;
    }
    li {
      padding: 0 8px;
      font-size: 0.84rem;
      gap: 8px;
    }
    li small {
      font-size: 0.72rem;
    }
    .hint {
      padding: 8px 14px;
      font-size: 0.72rem;
      gap: 5px;
    }
    .now {
      gap: 6px;
      font-size: 0.75rem;
      padding: 0 3px;
    }
    .now strong {
      font-size: 1.15rem;
    }
    .hours,
    .accents div {
      gap: 2px;
    }
    .hours {
      font-size: 0.85rem;
    }
    .hours small {
      font-size: 0.62rem;
    }
    figcaption {
      font-size: 0.8rem;
    }
    button {
      padding: 5px 7px;
    }
    .utilities button {
      padding: 2px 7px;
    }
  }
  @media (max-width: 23rem) {
    .query > svg:first-child,
    .hint img {
      display: none;
    }
    .query {
      padding: 0 10px;
      gap: 4px;
    }
    .utilities {
      font-size: 0.72rem;
    }
  }
</style>

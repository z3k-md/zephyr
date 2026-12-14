<script setup lang="ts">
  import { withBase } from 'vitepress';
  import { data as release } from '../release.data';
  import Landscape from './Landscape.vue';
  import BarPreview from './BarPreview.vue';

  const examples = [
    ['fig', 'Launch Figma', '/features/apps-and-windows'],
    ['tide times', 'Search the web', '/guide/the-bar#type'],
    ['!f coast', 'Find files and folders with “coast” in the name', '/features/files'],
    ['e accent', 'Copy a letter like é, è or ê', '/features/accents'],
    ['weather', 'See your local forecast', '/features/weather'],
  ];
</script>

<template>
  <main>
    <section class="hero">
      <Landscape />
      <div class="intro">
        <h1>One search <em>to rule them all.</em></h1>
        <p>
          Launch any app, search the web, find a file, or get a quick answer from anywhere on
          Windows or MacOS.
        </p>
        <div class="downloads">
          <a :href="release.windows ?? release.url">
            <svg viewBox="0 0 20 20" aria-hidden="true">
              <path d="M1 1h8.2v8.2H1zm9.8 0H19v8.2h-8.2zM1 10.8h8.2V19H1zm9.8 0H19V19h-8.2z" />
            </svg>
            Download for Windows
          </a>
          <a :href="release.macos ?? release.url" aria-label="Download for macOS, Apple silicon">
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path
                d="M17.4 12.7c0-2.9 2.4-4.3 2.5-4.4-1.4-2-3.5-2.3-4.2-2.3-1.8-.2-3.5 1-4.4 1S9.1 6 7.6 6C5.7 6 3.9 7.1 3 8.8c-2 3.5-.5 8.7 1.4 11.5.9 1.3 1.9 2.8 3.4 2.7 1.3 0 1.9-.9 3.8-.9s2.3.9 3.8.9c1.6 0 2.5-1.4 3.4-2.7a12 12 0 0 0 1.5-3.1c-.1 0-2.9-1.1-2.9-4.5ZM14.5 4.1c.8-1 1.4-2.4 1.3-3.8-1.2 0-2.7.8-3.5 1.8-.8.9-1.5 2.3-1.3 3.6 1.3.1 2.7-.6 3.5-1.6Z"
              />
            </svg>
            Download for macOS
          </a>
        </div>
        <div class="release">
          <a :href="release.url">{{ release.version ? `v${release.version}` : 'Releases' }}</a>
          <span>Windows x64 · Apple silicon</span>
          <a :href="withBase('/guide/install')">Install guide</a>
        </div>
      </div>
      <BarPreview />
    </section>
    <section class="guide wrap">
      <div>
        <p class="eyebrow">Using the bar</p>
        <h2>What can I type?</h2>
        <p>
          Open Zephyr with <kbd>Alt</kbd> + <kbd>Space</kbd> on Windows or <kbd>⌘</kbd> +
          <kbd>Space</kbd> on Mac. Start typing to see results. Press <kbd>Enter</kbd> to open the
          selected app, file or web search.
        </p>
        <a class="more" :href="withBase('/guide/the-bar')">Learn the shortcuts →</a>
      </div>
      <div class="examples">
        <a v-for="[query, label, path] in examples" :key="query" :href="withBase(path)">
          <code>{{ query }}</code
          ><span>{{ label }}</span
          ><span aria-hidden="true">→</span>
        </a>
        <a class="more" :href="withBase('/features')">Browse all features →</a>
      </div>
    </section>
  </main>
  <footer class="wrap">
    <a class="brand" :href="withBase('/')"
      ><img :src="withBase('/zephyr.svg')" width="28" height="28" alt="" /> Zephyr</a
    >
    <a :href="withBase('/roadmap')">Roadmap</a>
    <a :href="withBase('/contributing/develop')">Contribute</a>
    <a href="https://github.com/z3k-md/zephyr/issues">Report a bug</a>
    <a href="https://github.com/z3k-md/zephyr">GitHub ↗</a>
  </footer>
</template>

<style scoped>
  .hero {
    position: relative;
    isolation: isolate;
    background: var(--sky);
    text-align: center;
    padding: clamp(46px, 4.5vw, 76px) 20px 48px;
  }
  .intro {
    margin-bottom: 42px;
  }
  h1 {
    font-size: clamp(3.5rem, 5.75vw, 6rem);
    line-height: 1.04;
    font-weight: 610;
    letter-spacing: -0.055em;
    text-wrap: balance;
  }
  em {
    display: inline-block;
    font-family: Georgia, 'Times New Roman', serif;
    font-size: 1.08em;
    font-weight: 400;
    letter-spacing: -0.055em;
    color: #58449b;
  }
  :global(.dark .hero em) {
    color: #d1bcff;
  }
  .intro p {
    margin: 20px auto 28px;
    max-width: 600px;
    font-size: clamp(1rem, 1.4vw, 1.2rem);
    line-height: 1.6;
    letter-spacing: -0.015em;
    color: var(--vp-c-text-2);
    text-wrap: balance;
  }
  .downloads,
  .release,
  .downloads a,
  footer,
  .brand {
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .downloads {
    gap: 12px;
  }
  .downloads a {
    gap: 10px;
    padding: 0 20px;
    min-height: 50px;
    border-radius: 12px;
    color: white;
    background: #24213c;
    border: 1px solid #ffffff24;
    box-shadow:
      0 4px 10px #2b205415,
      0 1px 2px #251c4133;
    font-size: 0.9375rem;
    font-weight: 560;
    letter-spacing: -0.018em;
    transition:
      transform 160ms,
      box-shadow 160ms;
  }
  .downloads a + a {
    background: #fff;
    color: #24213c;
  }
  .downloads a:hover {
    transform: translateY(-2px);
    box-shadow:
      0 6px 16px #2b20542b,
      0 1px 2px #251c4133;
  }
  .downloads svg {
    width: 18px;
    height: 18px;
    fill: currentColor;
  }
  .release {
    flex-wrap: wrap;
    font-size: 0.8rem;
    margin-top: 14px;
    gap: 0 10px;
    color: var(--vp-c-text-2);
  }
  .release span::before,
  .release span::after {
    content: '·';
  }
  .release span::before {
    margin-right: 10px;
  }
  .release span::after {
    margin-left: 10px;
  }
  .release a {
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .wrap {
    width: min(1056px, 88%);
    margin: 0 auto;
  }
  .guide {
    display: grid;
    grid-template-columns: 2fr 3fr;
    gap: 10%;
    padding: clamp(60px, 8vw, 116px) 0;
  }
  h2 {
    font-size: clamp(2rem, 3.1vw, 2.7rem);
    line-height: 1.15;
    letter-spacing: -0.05em;
    font-weight: 620;
    margin: 10px 0 20px;
  }
  .guide p:not(.eyebrow) {
    color: var(--vp-c-text-2);
    line-height: 1.95;
  }
  kbd {
    border: 1px solid var(--vp-c-divider);
    box-shadow: 0 1px 0 var(--vp-c-divider);
    border-radius: 5px;
    padding: 2px 6px;
    font-size: 0.84rem;
    color: var(--vp-c-text-1);
    background: var(--vp-c-bg-soft);
  }
  .examples a:not(.more) {
    display: grid;
    grid-template-columns: 8.5rem 1fr auto;
    align-items: center;
    gap: 12px;
    padding: 18px 0;
    border-bottom: 1px solid var(--vp-c-divider);
    font-size: 0.95rem;
  }
  code {
    color: var(--vp-c-brand-1);
    font-size: 0.9rem;
  }
  .more {
    color: var(--vp-c-brand-1);
    display: inline-block;
    font-size: 0.92rem;
    margin-top: 22px;
    font-weight: 600;
  }
  .more:hover {
    text-decoration: underline;
    text-underline-offset: 4px;
  }
  footer {
    border-top: 1px solid var(--vp-c-divider);
    gap: 24px;
    padding: 32px 0 48px;
    color: var(--vp-c-text-2);
    font-size: 0.88rem;
  }
  .brand {
    margin-right: auto;
    font-weight: 650;
    color: var(--vp-c-text-1);
    gap: 8px;
    font-size: 1.1rem;
    letter-spacing: -0.04em;
  }
  .guide a:hover,
  footer a:hover,
  .release a:hover {
    color: var(--vp-c-brand-1);
  }
  @media (max-width: 52rem) {
    h1 {
      font-size: clamp(2.1rem, 10.4vw, 4.2rem);
    }
    em {
      display: block;
    }
    .guide {
      grid-template-columns: 1fr;
      gap: 24px;
    }
    footer {
      flex-wrap: wrap;
      justify-content: start;
      gap: 14px 18px;
    }
    .brand {
      width: 100%;
      justify-content: start;
    }
  }
  @media (max-width: 34rem) {
    .hero {
      padding: 34px 14px 38px;
    }
    .intro {
      margin-bottom: 38px;
    }
    .intro p {
      font-size: 0.98rem;
      margin: 16px auto 22px;
    }
    .downloads {
      flex-direction: column;
      gap: 9px;
    }
    .downloads a {
      min-height: 45px;
      width: min(100%, 260px);
    }
    .release {
      font-size: 0.72rem;
      gap: 0 6px;
    }
    .release span::before {
      margin-right: 6px;
    }
    .release span::after {
      margin-left: 6px;
    }
    .examples a:not(.more) {
      grid-template-columns: 6.5rem 1fr auto;
      font-size: 0.88rem;
    }
    code {
      font-size: 0.78rem;
    }
  }
  @media (max-width: 23rem) {
    .release span {
      order: -1;
      width: 100%;
    }
    .release span::before,
    .release span::after {
      content: none;
    }
    .release {
      gap: 4px 16px;
    }
  }
</style>

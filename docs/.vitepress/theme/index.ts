import type { Theme } from 'vitepress';
import DefaultTheme from 'vitepress/theme';
import { h } from 'vue';
import FeatureMeta from './FeatureMeta.vue';
import NotYet from './NotYet.vue';
import './custom.css';

export default {
  extends: DefaultTheme,
  Layout: () =>
    h(DefaultTheme.Layout, null, {
      'doc-before': () => h(FeatureMeta),
      'doc-footer-before': () => h(NotYet),
    }),
} satisfies Theme;

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import matter from 'gray-matter';
import { defineConfig } from 'vitepress';
import type { DefaultTheme } from 'vitepress';

const configDir = path.dirname(fileURLToPath(import.meta.url));
const docsRoot = path.join(configDir, '..');
const featuresDir = path.join(docsRoot, 'features');

type SidebarItem = DefaultTheme.SidebarItem;

const GROUP_LABELS: Record<string, string> = {
  bar: 'Bar and search',
  utilities: 'Utilities',
  account: 'Account',
};

type Ranked = { title: string; item: SidebarItem };

function buildFeaturesSidebar(): SidebarItem[] {
  const buckets: Record<'bar' | 'utilities' | 'account' | 'planned', Ranked[]> = {
    bar: [],
    utilities: [],
    account: [],
    planned: [],
  };

  let files: string[] = [];
  try {
    if (fs.existsSync(featuresDir)) {
      files = fs.readdirSync(featuresDir).filter((name) => name.endsWith('.md'));
    }
  } catch {
    return [];
  }

  for (const file of files) {
    const slug = file.replace(/\.md$/, '');
    let title = slug;
    let status: string | undefined;
    let group: string | undefined;
    try {
      const raw = fs.readFileSync(path.join(featuresDir, file), 'utf8');
      const { data } = matter(raw);
      title = typeof data.title === 'string' ? data.title : slug;
      status = typeof data.status === 'string' ? data.status : undefined;
      group = typeof data.group === 'string' ? data.group : undefined;
    } catch {
      // keep defaults
    }

    const item: SidebarItem = {
      text: status === 'in-progress' ? `${title} (in progress)` : title,
      link: `/features/${slug}`,
    };

    if (status === 'planned') {
      buckets.planned.push({ title, item });
    } else if (group === 'bar' || group === 'utilities' || group === 'account') {
      buckets[group].push({ title, item });
    }
  }

  const sortByTitle = (a: Ranked, b: Ranked) =>
    a.title.localeCompare(b.title, undefined, { sensitivity: 'base' });

  const sidebar: SidebarItem[] = [];
  for (const key of ['bar', 'utilities', 'account'] as const) {
    const items = buckets[key].sort(sortByTitle).map((entry) => entry.item);
    if (items.length > 0) {
      sidebar.push({ text: GROUP_LABELS[key], collapsed: key !== 'account', items });
    }
  }
  const planned = buckets.planned.sort(sortByTitle).map((entry) => entry.item);
  if (planned.length > 0) {
    sidebar.push({ text: 'Planned', collapsed: true, items: planned });
  }
  return sidebar;
}

const guideGroup: SidebarItem = {
  text: 'Getting started',
  items: [
    { text: 'Install Zephyr', link: '/guide/install' },
    { text: 'Using the bar', link: '/guide/the-bar' },
    { text: 'All features', link: '/features' },
  ],
};

const roadmapLink: SidebarItem = { text: 'Roadmap', link: '/roadmap' };

const featureBlocks = buildFeaturesSidebar();

const featuresSidebar: SidebarItem[] = [guideGroup, ...featureBlocks, roadmapLink];

const contributingSidebar: SidebarItem[] = [
  {
    text: 'Contributing',
    items: [
      { text: 'Local development', link: '/contributing/develop' },
      { text: 'Branches and checks', link: '/contributing/branches' },
      { text: 'Releases', link: '/contributing/release' },
      { text: 'Writing documentation', link: '/contributing/docs' },
    ],
  },
];

export default defineConfig({
  title: 'Zephyr',
  description:
    'Launch apps, search the web and find files from one search bar on Windows and macOS.',
  head: [['link', { rel: 'icon', href: '/zephyr.svg', type: 'image/svg+xml' }]],
  transformPageData(page) {
    if (page.frontmatter.summary) page.description = page.frontmatter.summary;
  },
  markdown: {
    config(markdown) {
      markdown.core.ruler.before('block', 'zephyr-intro', (state) => {
        const { title, summary } = state.env.frontmatter ?? {};
        if (title && summary && !state.inlineMode) {
          state.src = `# ${title}\n\n${summary}\n\n${state.src}`;
        }
      });
    },
  },
  cleanUrls: true,
  lastUpdated: true,
  themeConfig: {
    logo: { src: '/zephyr.svg', alt: '' },
    notFound: {
      title: 'Page not found',
      quote: 'Try searching the documentation or browse the list of Zephyr features.',
      link: '/features',
      linkText: 'Browse all features',
      linkLabel: 'Browse all Zephyr features',
    },
    search: {
      provider: 'local',
    },
    editLink: {
      pattern: 'https://github.com/z3k-md/zephyr/edit/develop/docs/:path',
    },
    socialLinks: [{ icon: 'github', link: 'https://github.com/z3k-md/zephyr' }],
    nav: [
      { text: 'Guide', link: '/guide/install', activeMatch: '^/guide/' },
      { text: 'Features', link: '/features', activeMatch: '^/features' },
      { text: 'Roadmap', link: '/roadmap' },
      { text: 'Contributing', link: '/contributing/develop', activeMatch: '/contributing/' },
      {
        text: 'Download',
        link: 'https://github.com/z3k-md/zephyr/releases/latest',
      },
    ],
    sidebar: {
      '/guide/': featuresSidebar,
      '/features': featuresSidebar,
      '/roadmap': featuresSidebar,
      '/contributing/': contributingSidebar,
    },
  },
});

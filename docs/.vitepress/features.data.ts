import { createContentLoader } from 'vitepress';

const loader = createContentLoader('features/*.md', {
  transform(pages) {
    return pages
      .map(({ url, frontmatter }) => ({
        url,
        title: String(frontmatter.title),
        summary: String(frontmatter.summary),
        group: String(frontmatter.group),
        status: String(frontmatter.status),
        gaps: (frontmatter.gaps ?? []) as string[],
      }))
      .sort((left, right) => left.title.localeCompare(right.title, 'en'));
  },
});

export declare const data: Awaited<ReturnType<typeof loader.load>>;
export default loader;

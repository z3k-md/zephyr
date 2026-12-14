---
title: Writing documentation
summary: Write one page per feature. Its metadata feeds the sidebar, feature directory, search and roadmap.
---

## Layout

| Path                 | Contents                                                  |
| -------------------- | --------------------------------------------------------- |
| `docs/index.md`      | Homepage and product preview                              |
| `docs/guide/`        | Installation and first steps                              |
| `docs/features.md`   | Directory of available features                           |
| `docs/features/`     | One Markdown page per feature                             |
| `docs/roadmap.md`    | Planned work and current limitations                      |
| `docs/contributing/` | Development, checks, releases and documentation           |
| `docs/.vitepress/`   | Site configuration, theme, data loaders and `unowned.txt` |

## Feature pages

Create a file in `docs/features/` with a short, stable filename. Use the frontmatter to describe what the reader can do, where it works and which source files implement it.

```yaml
---
title: Clipboard history
summary: Find an earlier copy and paste it into the active app.
status: shipped
group: utilities
platforms: [windows, macos]
since: 2.4.0
code:
  - src-tauri/src/clipboard/**
  - src-tauri/src/commands/clipboard.rs
  - src/bar/ClipboardView.vue
gaps:
  - Clipboard sync
---
```

| Status        | When to use it                                               |
| ------------- | ------------------------------------------------------------ |
| `planned`     | Work hasn’t started. Omit platforms and version.             |
| `in-progress` | Development has started. The feature may be disabled.        |
| `partial`     | People can use part of the feature. Describe what’s missing. |
| `shipped`     | The feature works on `develop`.                              |

Use `bar`, `utilities` or `account` for `group`. List supported platforms as `windows`, `macos` or `linux`. For a shipped or partial feature, set `since` to the first release containing its main commit, without the `v`.

The site generates the heading and introduction from `title` and `summary`. Don’t repeat them in the body. Start with a command the reader can try, then explain what happens. Use descriptive headings for longer tasks. Put shortcuts in a **Keys** table and give exact settings paths. Include privacy details when a feature handles personal data.

Guide pages use `title`, `summary` and optional `code` patterns. They don’t need a status or a feature group.

## Rules

- Update the page in the same commit as a change in behavior. Start new work as `in-progress` and change it to `shipped` when it’s usable on `develop`.
- For a refactor with no visible change, add a `Docs: none` trailer to the commit message.
- Use `gaps` for missing capabilities. Report bugs in [GitHub Issues](https://github.com/z3k-md/zephyr/issues). Keep owners, dates and priorities in the tracker.

## docs-check

```bash
bun run docs:check
node scripts/docs-check.mjs --all
```

The first command compares changes with the merge base of `origin/develop`. The second checks the full tree. Both report invalid feature metadata, stale source patterns and files in `src/` or `src-tauri/src/` that no page covers. List intentionally unmapped files in `docs/.vitepress/unowned.txt`.

The change check also warns if a page’s source files changed without a page edit, unless a commit in the range includes `Docs: none`. These warnings don’t fail the command. Review them in `bun run check` or the advisory **Docs** job in GitHub Actions.

## Preview and publish

Run `bun run docs:dev` for a local preview and `bun run docs:build` to check the production build. Vercel uses `vercel.json` and builds two sites:

- `develop` publishes the [development preview](https://zephyr-develop.zee.md).
- `main` publishes [zephyr.zee.md](https://zephyr.zee.md).

The homepage reads the latest published GitHub release at build time. If the installer URLs aren’t available, the buttons point to the release page. The first production build can finish before the installers are published, so [Release](/contributing/release) calls `VERCEL_DOCS_DEPLOY_HOOK` after publication to refresh the links.

To rebuild manually, open the **zephyr** project in the **z3k-md** Vercel team and redeploy the latest production deployment. Keep `VERCEL_DEEP_CLONE=true` so **Last updated** can use the full Git history.

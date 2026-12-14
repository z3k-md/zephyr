---
title: Bookmarks
summary: Find a saved page by title or URL across your Chromium browsers.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.6.0
code:
  - src-tauri/src/bookmarks.rs
---

Type `!bm music` to search bookmarks in Chrome, Edge, Brave, Vivaldi, Arc and other Chromium browsers. Zephyr reads the bookmark files in your browser profiles when you search.

## Open a bookmark {#keys}

Press **Enter** to open the selected bookmark in your default browser. With the [browser extension](/features/browser-extension), Zephyr can switch to a matching tab instead of opening a duplicate.

## Without a scope

If you have a bookmark titled “Music”, typing `music` alone selects it unless an app also matches. Up to two less exact matches can appear farther down the list. Select one with **↑** or **↓** before pressing **Enter**.

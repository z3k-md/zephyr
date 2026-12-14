---
title: Browser extension
summary: Reuse open tabs when you follow bookmarks and block distracting sites during focus sessions.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.6.0
code:
  - extension/**
  - src-tauri/src/browser.rs
  - src-tauri/src/loopback.rs
---

The extension works with Chrome, Edge, Brave and other Chromium browsers. Without it, [bookmarks](/features/bookmarks) still open in new tabs and [focus sessions](/features/timers-and-focus) still run, but Zephyr can’t block websites.

## Install the extension

1. Download and extract the [Zephyr source](https://github.com/z3k-md/zephyr) or use a local checkout. Find the `extension` folder containing `manifest.json`.
2. Open `chrome://extensions` in Chrome or `edge://extensions` in Edge.
3. Turn on **Developer mode**, select **Load unpacked** and choose the `extension` folder.

If you update the files, click **Reload** on the extension page. If you installed an older version without the manifest key, remove it and load the folder again.

## How tabs match

Open a bookmark from the bar. If a tab already has that URL, Zephyr switches to it. A bookmark without a query string can also match a page under the same path. For example, a bookmark for `music.youtube.com` can take you back to the song that’s playing.

## Settings

Add sites in **Settings → Focus**. During a session, the extension replaces matching pages with a countdown, including open tabs and subdomains. It stores the list and end time in browser session storage so the block survives an extension worker restart.

## How it works

The extension uses `tabs`, `webNavigation`, `alarms` and `storage`. It communicates with Zephyr on this computer over `ws://127.0.0.1:47391`. Zephyr accepts only the extension ID set by the manifest key, `akdgnalpenplabkcifocffknemieldni`.

If the connection isn’t ready, Zephyr uses a local redirect at `http://127.0.0.1:<port>/zephyr/open?u=<page>`. The extension can still switch to an existing tab and close the duplicate.

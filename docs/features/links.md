---
title: Zephyr links
summary: Send a query to Zephyr from a shortcut, script or another app.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.4.0
code:
  - src-tauri/src/deeplink.rs
---

Install Zephyr to register the `zephyr://` scheme. On macOS, the installed app handles these links. Encode spaces and other special characters in the `q` parameter.

## Prepare a query

`zephyr://open?q=5%20km%20to%20miles` summons the bar with `5 km to miles` already entered. You can edit the text or press **Enter** to copy the answer.

## Search the web

`zephyr://search?q=coastal%20trails` searches Google immediately. If the text is an HTTP or HTTPS address, Zephyr opens the page instead.

Neither type of link can launch an app, open a local file, change settings or execute a shell command on its own.

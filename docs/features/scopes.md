---
title: Scopes
summary: Limit a search to one source, such as files, bookmarks or settings.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.0.0
code:
  - src-tauri/src/query/**
  - src-tauri/src/settings.rs
  - src-tauri/src/suggest.rs
gaps:
  - Third-party macOS settings extensions in !set
---

Type `!f coast` to find files named “coast”. Already typed `coast`? Add `!f` at the end instead. The label in front of your text shows which scope is active. Press **Enter** to open the first match, or use **↑** and **↓** to choose another.

## Search shortcuts

| Type          | Search in                                                                     |
| ------------- | ----------------------------------------------------------------------------- |
| `!app`        | [Apps and installed Steam games](/features/apps-and-windows)                  |
| `!f`, `!file` | [Files and folders](/features/files) by name                                  |
| `!bm`         | [Chromium bookmarks](/features/bookmarks) by title or URL                     |
| `!set`        | Zephyr settings, Windows Settings and Control Panel, or macOS System Settings |
| `!emoji`      | [Emoji and symbols](/features/emoji) by name or keyword                       |

Try `!set bluetooth` or `display !set`. Type `!set` alone to see Zephyr’s settings first, then the system settings you use most. Opening a setting moves it up the list for next time.

You can also jump straight to [notes](/features/notes) with `!note`, [clipboard history](/features/clipboard) with `!clip`, the [shell](/features/shell) with `!sh` or `>`, and the [typing test](/features/typing-test) with `!type`.

## Without a scope

Zephyr treats unrecognized `!words` as ordinary text. A search can include up to two extra rows for settings, bookmarks or previously opened files. Use the arrow keys to select one. An exact bookmark title can take the first row unless an app also matches.

---
title: Emoji and symbols
summary: Search by name or keyword and paste an emoji or symbol into your text.
status: shipped
group: utilities
platforms: [windows, macos]
code:
  - src/bar/emoji/**
  - src/bar/EmojiGrid.vue
  - src-tauri/src/commands/emoji.rs
  - scripts/emoji.mjs
---

Type `:fire` or `:arrow` to search the grid. You can also type `!emoji` to browse, or add the scope after a word, as in `fire !emoji`.

## Keys

| Key                             | Action                           |
| ------------------------------- | -------------------------------- |
| Arrow keys                      | Move around the grid             |
| Page Up or Page Down            | Move one page                    |
| Tab                             | Change skin tone where supported |
| Enter                           | Paste into the active app        |
| Ctrl + Enter (⌘ + Enter on Mac) | Copy without pasting             |

Zephyr remembers recent choices and your preferred skin tone in your settings file.

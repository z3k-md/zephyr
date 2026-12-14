---
title: Files
summary: Find a file by name, preview it or drag it into another app.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.3.0
code:
  - src-tauri/src/files.rs
  - src-tauri/src/commands/files.rs
  - src/bar/FilePreviewPane.vue
  - src/bar/dragOut.ts
gaps:
  - Searching inside files
  - Sorting by modification date
---

Type `!f coast` to search for files and folders with “coast” in the name. Press **Enter** to open a match. To attach a file to a message, drag its row into the message window.

You can omit `!f` for files you’ve opened from Zephyr before. Up to two matches can appear below the other rows. Use the arrow keys to select one.

## Keys

| Windows          | macOS         | Action                           |
| ---------------- | ------------- | -------------------------------- |
| Shift + Space    | Shift + Space | Preview the file next to the bar |
| Esc              | Esc           | Close the preview                |
| Ctrl + Enter     | ⌘ + Enter     | Show in Explorer or Finder       |
| Ctrl + Shift + C | ⌘ + Shift + C | Copy the full path               |
| Enter            | Enter         | Open the file or folder          |

## Settings

Zephyr indexes names in your home folder by default. It skips hidden folders, files excluded by `.gitignore`, `node_modules` and build caches.

If something is missing, open **Settings → Files**. Check which folders Zephyr searches and skips, add a folder or rebuild the index. You can also return to searching just your home folder.

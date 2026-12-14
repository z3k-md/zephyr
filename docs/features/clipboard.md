---
title: Clipboard history
summary: Find something you copied earlier and paste it into the app you’re using.
status: shipped
group: utilities
platforms: [windows, macos]
since: 2.4.0
code:
  - src-tauri/src/clipboard/**
  - src-tauri/src/commands/clipboard.rs
  - src-tauri/src/clip_cycle.rs
  - src-tauri/src/keyhook.rs
  - src/bar/ClipboardView.vue
  - src/clipcycle/**
gaps:
  - Clipboard sync
---

Press **Alt + Shift + V** on Windows or **⌘ + Shift + V** on macOS. You can also type `!clip` in the bar. Search text, links, colors, images and files, including words in screenshots if image text search is on.

## Keys

| Windows       | macOS         | Action                    |
| ------------- | ------------- | ------------------------- |
| ↑ or ↓        | ↑ or ↓        | Select an item            |
| Enter         | Enter         | Paste into the active app |
| Ctrl + Enter  | ⌘ + Enter     | Copy without pasting      |
| Shift + Enter | Shift + Enter | Paste as plain text       |
| Tab           | Tab           | Switch the type filter    |
| Ctrl + K      | ⌘ + K         | Show more actions         |

### Clipboard cycler (Windows)

To browse earlier copies without summoning the bar, turn on **Ctrl+C, then ↑ steps through history** in **Settings → Clipboard**.

1. Copy with **Ctrl + C** and keep holding **Ctrl**.
2. Press **↑** or **↓** to preview earlier copies in a small overlay.
3. Release **Ctrl** to put the selection on the clipboard, or press **V** while holding **Ctrl** to paste it. Press **Esc** to cancel without changing the clipboard.

## Settings

In **Settings → Clipboard**, change the shortcut, choose how long to keep copies, enable text search in images or turn history off. On macOS, choose **Allow pasting** to grant the Accessibility permission Zephyr needs to paste into other apps.

## Privacy

History stays on this computer. Zephyr encrypts saved items and keeps the key in the system keychain (Credential Manager on Windows). It skips copies marked private and excludes known password managers by default. Add other app names or bundle IDs under **Never record from**.

---
title: Notes
summary: Write a rich-text note over your work and find it again from the bar.
status: shipped
group: utilities
platforms: [windows, macos]
since: 2.4.0
code:
  - src-tauri/src/notes.rs
  - src-tauri/src/note_windows.rs
  - src-tauri/src/commands/notes.rs
  - src/notes/**
---

Press **Ctrl + Alt + N** on Windows or **⌥ + ⌘ + N** on macOS to bring up a small note window. Zephyr saves as you type and reopens any notes you left open when it restarts.

## Find a note

Type `!note` in the bar, then enter a few words. Use **↑** and **↓** to select an existing note or the option to create one. Press **Enter** to open it.

## Settings

Go to **Settings → Notes** to change the shortcut, browse your notes or choose **Show notes folder**. Each note is an HTML file in Zephyr’s settings folder. Notes [don’t sync across devices](/features/sync).

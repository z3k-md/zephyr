---
title: Hotkeys and aliases
summary: Run a command from any app with a hotkey, or give it a short name to type in the bar.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.0.0
code:
  - src-tauri/src/shortcut.rs
  - src-tauri/src/bindings.rs
  - src-tauri/src/commands/shortcuts.rs
  - src/settings/ShortcutsSection.vue
  - src/components/ShortcutRecorder.vue
---

A **hotkey** works even when the bar is closed. An **alias** works inside the bar. For example, give a launch group called “Client projects” the alias `work` so you don’t have to type its full name.

## Assign a shortcut

1. Find an app, bookmark, setting, command or [launch group](/features/launch-groups) in the bar.
2. Select the row and press **Ctrl + K** on Windows or **⌘ + K** on macOS.
3. Choose **Set hotkey or alias**, then record a key combination or enter an alias.

For a command that accepts text, type the alias followed by a space to start entering that text. A **direct** alias runs as soon as you type it.

## Settings

Use **Settings → Shortcuts** to edit bindings or add commands for utilities such as [notes](/features/notes) and the [color picker](/features/color-picker).

To change the key combination that summons the bar itself, go to **Settings → General → Summon shortcut**.

---
title: System resources
summary: See which apps are using your computer’s CPU, memory, GPU and network connection.
status: shipped
group: utilities
platforms: [windows, macos]
since: 2.8.0
code:
  - src-tauri/src/resources.rs
  - src-tauri/src/gpu.rs
  - src-tauri/src/cputemp.rs
  - src-tauri/src/temps.rs
  - src-tauri/src/stats.rs
  - src-tauri/src/commands/resources.rs
  - src/bar/Resource*.vue
  - src/bar/ResourcesView.vue
---

Type `top` or select **System Resources**. Apps appear above background processes. The small charts show roughly the last 15 minutes, with the most recent readings on the right.

## Keys

| Windows       | macOS         | Action                    |
| ------------- | ------------- | ------------------------- |
| ↑ or ↓        | ↑ or ↓        | Select a process          |
| Tab           | Tab           | Change the sort order     |
| Shift + Space | Shift + Space | Inspect the process       |
| Enter         | Enter         | Switch to the app         |
| Ctrl + K      | ⌘ + K         | Show more actions         |
| Delete        | ⌘ + Backspace | Quit the selected process |

## Settings

In **Settings → Resources**, turn on **Show CPU, GPU and memory in the status bar**. Click those readings to return to the full process list.

On Windows, **Show CPU temperature** installs the PawnIO driver and a Zephyr helper that runs as administrator. Windows asks for permission to set it up and again to remove the helper when you turn it off.

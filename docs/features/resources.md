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
  - src-tauri/src/elevated.rs
  - src-tauri/src/quit_helper.rs
  - src-tauri/src/temps.rs
  - src-tauri/src/stats.rs
  - src-tauri/src/commands/resources.rs
  - src/bar/Resource*.vue
  - src/bar/resourceHistory*.ts
  - src/settings/helperSwitch*.ts
---

Type `top` or select **System Resources**. Apps appear above background processes. The overview charts fill as readings arrive and show up to 15 minutes of history. Select CPU, Memory or GPU for a closer look, or Network to check your connection.

App rows show up to a minute of recent CPU activity while Resources is open. Sort by Memory to see memory trends instead. Press **Shift + Space** or click **Info** to inspect the selected app beside the list. Use the arrow keys to compare apps, then press **Esc** to close the inspector.

## Keys

| Windows       | macOS         | Action                      |
| ------------- | ------------- | --------------------------- |
| ↑ or ↓        | ↑ or ↓        | Select a process            |
| Tab           | Tab           | Change the sort order       |
| Shift + Space | Shift + Space | Inspect the process         |
| Enter         | Enter         | Switch to the app           |
| Ctrl + K      | ⌘ + K         | Show more actions           |
| Delete        | ⌘ + Backspace | Force quit the selected app |

## Settings

In **Settings → Resources**, turn on **Show CPU, GPU and memory in the status bar**. Click those readings to return to the full process list.

On Windows, **Show CPU temperature** installs the PawnIO driver and a Zephyr helper that runs as administrator. Windows asks for permission to set it up and again to remove the helper when you turn it off.

## Force quit

Press **Delete** (**⌘ + Backspace** on a Mac), then **Enter**, to force quit the selected app. It ends at once, with every one of its processes. On Windows that includes the helpers it started from its own folder, so apps that hide in the tray close too. A program run straight from a shared folder, such as Downloads or a drive's root, ends alone. Explorer, Finder and the Dock are restarted instead; use **Shift + Delete** (**⌥ + ⌘ + Backspace**) to force quit them.

Zephyr can end your own apps by itself. Services, apps running as administrator and other users' processes need an administrator. On Windows, turn on **Force quit any process** in **Settings → Resources** to set up a Zephyr helper that runs as administrator and ends them without asking each time. Windows asks for permission once to set it up, and again to remove it when you turn it off. Processes Windows can't run without are never force quit. The helper takes requests only from Zephyr, as you, so anything already running as you could use it too; that is the trade for never being asked.

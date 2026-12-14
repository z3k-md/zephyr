---
title: Apps and windows
summary: Launch an app or Steam game, or switch to one that’s already running.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.1.0
code:
  - src-tauri/src/apps.rs
  - src-tauri/src/running.rs
  - src-tauri/src/steam.rs
  - src-tauri/src/icons.rs
  - src-tauri/src/commands/apps.rs
  - src/bar/appIcons.ts
gaps:
  - Switching between individual windows of the same app on macOS
---

Type the start of a name, like `chr` for Chrome, or initials, like `vsc` for Visual Studio Code. Press **Enter** to open the app. To exclude web searches and other matches, type `!app` before the name.

## Switch windows

On **Windows**, type part of a window title to go straight to it. For example, if you have several documents open, search for the document title instead of the editor. On **macOS**, selecting a running app brings the app to the front.

## Window actions {#keys}

Press **Ctrl + K** on Windows to choose another window, open a new one, close a window or quit the app. On macOS, press **⌘ + K** to quit the selected app.

To open several apps together, create a [launch group](/features/launch-groups).

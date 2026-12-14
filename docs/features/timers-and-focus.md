---
title: Timers and focus
summary: Set a reminder or start a focus session that keeps distracting apps and sites out of the way.
status: shipped
group: utilities
platforms: [windows, macos]
since: 2.11.0
code:
  - src-tauri/src/timer.rs
  - src-tauri/src/focus.rs
  - src-tauri/src/countdown.rs
  - src-tauri/src/commands/countdown.rs
  - src/bar/timers.ts
  - src/bar/timers.test.ts
  - src/bar/useTimers.ts
  - src/bar/FocusStrip.vue
  - src/bar/focusBlock.test.ts
  - src/settings/FocusSection.vue
---

Type `timer 5m tea` and press **Enter**. After five minutes you’ll get a notification labeled “tea”. Type `timer` alone to pick 5, 10 or 15 minutes.

## Start a focus session

| Type                 | Duration                                 |
| -------------------- | ---------------------------------------- |
| `focus`              | Choose 25, 50 or 90 minutes              |
| `focus 50m`          | 50 minutes                               |
| `focus 1h deep work` | One hour, labeled “deep work”            |
| `focus deep work`    | Your default length, labeled “deep work” |

Only one focus session can run at a time. Starting another replaces it. The footer shows the time remaining. To stop a timer or end a session early, select its row and press **Enter**.

## Settings

In **Settings → Focus**, set the default session length and the length of the break timer that starts afterward. Set **Break** to `0` to skip it.

Choose apps to minimize on Windows or hide on macOS. Add websites under **Sites to block** and install the [browser extension](/features/browser-extension). Without the extension the timer still works, but the websites stay accessible.

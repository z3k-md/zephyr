---
title: Power
summary: Lock your computer, put it to sleep or schedule a shutdown or restart.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.6.0
code:
  - src-tauri/src/power.rs
  - src-tauri/src/commands/power.rs
  - src/bar/usePower.ts
  - src/bar/power.ts
---

Type a command and check the first row before pressing **Enter**. Save your work before you shut down, restart or sign out.

| Command                             | What happens                                                                     |
| ----------------------------------- | -------------------------------------------------------------------------------- |
| `lock` or `sleep`                   | Locks the computer or puts it to sleep immediately                               |
| `shutdown`, `restart` or `sign out` | Asks you to confirm before continuing                                            |
| `shutdown in 30m`                   | Schedules a shutdown in 30 minutes                                               |
| `restart at 11pm`                   | Schedules a restart for 11 PM                                                    |
| `cancel shutdown`                   | Cancels a pending power action                                                   |
| `bios`                              | Restarts into UEFI firmware settings on Windows. You can’t schedule this action. |

## Keys

If a confirmation appears, press **Enter** again to continue or **Esc** to back out. Lock and sleep don’t ask for a second keypress.

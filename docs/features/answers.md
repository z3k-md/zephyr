---
title: Answers
summary: Calculate, convert units and look up dates or time zones without opening another app.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.4.0
code:
  - src-tauri/src/answer.rs
  - src/bar/answerHistory.ts
  - src-tauri/src/net/ip.rs
  - src-tauri/src/net/ports.rs
  - src/bar/PortCard.vue
---

Type an expression in the bar. The answer appears in the first row as you type. Press **Enter** to copy it. Answers you’ve copied before appear underneath.

## Examples

| Try this                | Result                                                    |
| ----------------------- | --------------------------------------------------------- |
| `12 * 7`                | The product, `84`                                         |
| `5 km to miles`         | The distance in miles                                     |
| `time in tokyo`         | The current time in Tokyo                                 |
| `3pm pst to cet`        | The same moment in Central European Time                  |
| `week` or `day of year` | The current week or day number                            |
| `unix` or `now iso`     | The current time as a Unix timestamp or ISO date and time |
| `1760000000 unix`       | The date and time for a Unix timestamp                    |

## Network details

Type `ip` for local and public IP addresses. To open [Network](/features/network), press **Ctrl + Enter** on Windows or **⌘ + Enter** on macOS.

Type `ports` to list listening ports. To see what’s using port 3000, try `port 3000` or `:3000`.

## Select a process {#keys}

On a port query, **↑** and **↓** select a process. **Enter** runs the selected action instead of copying an answer. Check the action first, since it can quit the process.

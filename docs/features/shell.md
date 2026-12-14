---
title: Shell
summary: Run a command in the bar and watch its output, or send it to a terminal window.
status: shipped
group: utilities
platforms: [windows, macos]
since: 2.5.0
code:
  - src-tauri/src/shell.rs
  - src-tauri/src/handoff.rs
  - src-tauri/src/commands/shell.rs
  - src/shell/**
---

Type `>` or `!sh` followed by a command. Try `> pwd` to print the current directory. Recent commands appear as you type. Review the command before pressing **Enter**: it runs on your computer.

## Keys

| Windows      | macOS     | Action                      |
| ------------ | --------- | --------------------------- |
| Enter        | Enter     | Run in the bar              |
| Ctrl + Enter | ⌘ + Enter | Open in a terminal          |
| Ctrl + C     | ⌘ + C     | Interrupt a running command |
| Tab          | Tab       | Choose a recent command     |
| Ctrl + K     | ⌘ + K     | Show more actions           |

## Settings

On Windows, choose an available shell in **Settings → Terminal**: Git Bash, PowerShell or WSL. On macOS, Zephyr uses your login shell.

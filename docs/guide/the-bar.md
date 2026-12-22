---
title: Using the bar
summary: Summon the bar over any app, type what you need and press Enter to run the selected row.
code:
  - src/bar/BarView.vue
  - src/bar/ResultList.vue
  - src/components/RowIcon.vue
  - src/bar/rows.ts
  - src/bar/rows.test.ts
  - src/bar/lineup.ts
  - src/bar/lineup.test.ts
  - src/bar/platform.test.ts
  - src/bar/interpreter.ts
  - src/bar/interpreter.test.ts
  - src/bar/scopes.ts
  - src/bar/summon.ts
  - src/bar/summon.test.ts
  - src/bar/useRunKey.ts
  - src/bar/useTypeAhead.ts
  - src/bar/queryField.ts
  - src/bar/queryField.test.ts
  - src/bar/useSuggest*.ts
  - src/bar/views.ts
  - src/bar/viewShown*.ts
  - src/bar/google.ts
  - src/bar/footerStats.ts
  - src/bar/footerFit.ts
  - src/bar/footerFit.test.ts
  - src/grid/**
  - src-tauri/src/bar/**
  - src-tauri/src/suggest.rs
  - src-tauri/src/history.rs
  - src-tauri/src/commands/bar.rs
  - src-tauri/src/commands/search.rs
  - src-tauri/src/query/**
  - src/components/ActionMenu.vue
  - src/components/actionMenu.ts
  - src/components/KeyHints.vue
  - src/onboarding/OnboardingView.vue
---

The default shortcut is **Alt + Space** on Windows and **⌘ + Space** on macOS. Press it again to hide the bar. If you picked another shortcut during setup, use that instead.

## What to type {#type}

| Try this                   | What happens                                                                                                                 |
| -------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `vsc`                      | Finds Visual Studio Code by its initials, if installed. You can also type part of an [app name](/features/apps-and-windows). |
| `!f coast`                 | Searches [file and folder names](/features/files) for “coast”.                                                               |
| `5 km to miles`            | Shows the conversion. Press **Enter** to copy the [answer](/features/answers).                                               |
| `example.com/docs`         | Opens the address in your browser.                                                                                           |
| `best time to visit Kyoto` | Searches Google.                                                                                                             |

Watch the highlighted row before pressing **Enter**. If an app matches but you meant to search the web, select the Google row instead. Zephyr remembers that choice for the same text.

Faint text previews a completion. With the cursor at the end, press **→** or **End** to accept it. Completions stay off in [scoped searches](/features/scopes). You can also [speak a query](/features/voice).

## Keyboard shortcuts {#keys}

| Windows     | macOS    | Action                                |
| ----------- | -------- | ------------------------------------- |
| ↑ or ↓      | ↑ or ↓   | Select a row                          |
| Enter       | Enter    | Run the selected row                  |
| Alt + 1–9   | ⌘ + 1–9  | Run a row by number                   |
| Ctrl + K    | ⌘ + K    | Show actions for this row             |
| Ctrl + S    | ⌘ + S    | Open Settings                         |
| Ctrl + drag | ⌘ + drag | Move the bar on a grid                |
| Esc         | Esc      | Return to the main bar, then close it |

Hold **Alt** or **⌘** to see row numbers. On Windows, tapping **Alt** works too. **Shift + Enter** opens a Google search in AI Mode or launches a browser in a private window.

The actions menu depends on the row. You can copy a path, show a file in its folder, quit an app or [assign a hotkey or alias](/features/hotkeys-and-aliases).

## Before you type {#empty-bar}

Before you type, the bar shows recent searches and apps, frequently used utilities and your IP address. An upcoming [meeting](/features/calendar) can appear first.

In **Settings → General**, change **Summon shortcut** or use **When Zephyr opens** to choose whether to return to your last view. The bar remembers where you moved it.

## Readings in the footer {#footer}

Select a reading at the bottom of the bar to see [system resources](/features/resources), investigate a [connection problem](/features/network), check the [forecast](/features/weather) or join your next meeting.

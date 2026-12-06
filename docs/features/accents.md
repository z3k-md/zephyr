---
title: Accented letters
summary: A letter's accented variants, how to type each, and one key to copy it.
status: shipped
group: bar
platforms: [windows, macos]
code:
  - src/bar/AccentCard.vue
  - src/bar/accents.ts
  - src/bar/accents.test.ts
  - src/bar/useAccentCard.ts
---

`i accent`, `e accents`, `o accent marks` or `accents for u` show an accent card with every accented form of that letter, lowercase and uppercase. Under each one is how to type it: the Alt code on Windows (numpad, `Alt 0233` for é) or the Option sequence on a Mac (`⌥E e`), or its Unicode code point when there's neither. The line underneath names the one picked. Typing the letter uppercase (`E accent`) puts the uppercase row first. After a copy, reopening the bar within the resume time (Settings > General) brings the card back with that letter picked, so another is one key away.

## Keys

| Key             | Does                                              |
| --------------- | ------------------------------------------------- |
| 1–9, 0          | Copy that letter from the chosen row (0 is tenth) |
| Tab / Shift+Tab | Step through the letters                          |
| ↑ ↓             | Switch between lowercase and uppercase            |
| Enter           | Copy the letter picked and close the bar          |

---
title: Accented letters
summary: Find an accented letter, copy it or learn how to type it on your keyboard.
status: shipped
group: bar
platforms: [windows, macos]
code:
  - src/bar/AccentCard.vue
  - src/bar/accents.ts
  - src/bar/accents.test.ts
  - src/bar/useAccentCard.ts
---

Type `e accent` to see variants such as **é**, **è** and **ê**. Start with a capital letter (`E accent`) to put uppercase variants first. You can also try `i accents`, `o accent marks` or `accents for u`.

Under each character, Zephyr shows its Windows Alt code or Mac Option sequence. For **é**, hold **Alt** and type `0233` on the Windows numeric keypad, or press **⌥ + E** and then **E** on a Mac. If there’s no shortcut, you’ll see the Unicode code point.

## Keys

| Key                | Action                                                           |
| ------------------ | ---------------------------------------------------------------- |
| 1–9 or 0           | Copy by position in the current row. Use 0 for the tenth letter. |
| Tab or Shift + Tab | Move forward or back one letter                                  |
| ↑ or ↓             | Switch between lowercase and uppercase                           |
| Enter              | Copy the selected letter and close the bar                       |

If you summon the bar again within the resume interval set in **Settings → General**, the same letter stays selected.

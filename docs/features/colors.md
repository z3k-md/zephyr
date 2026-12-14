---
title: Colors
summary: Convert a color between formats, compare seven shades and check contrast against white and black.
status: shipped
group: bar
platforms: [windows, macos]
code:
  - src/bar/ColorCard.vue
  - src/bar/color.ts
  - src/bar/color.test.ts
  - src/bar/useColorCard.ts
---

Type a color value in the bar. The color card takes the place of the usual first answer. For a named color, use `color coral`. Typing just `coral` leaves the name available for app search.

## Supported formats

| Format | Example               |
| ------ | --------------------- |
| Hex    | `#c026d3`             |
| RGB    | `rgb(192 38 211)`     |
| HSL    | `hsl(296 70% 49%)`    |
| OKLCH  | `oklch(0.55 0.2 330)` |

## Keys

Use **↑** or **↓** to select the output format. **Tab** and **Shift + Tab** move between shades. Press **Enter** to copy the selected value and close the bar.

To start from a pixel on your screen, use the [color picker](/features/color-picker).

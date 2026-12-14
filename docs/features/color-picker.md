---
title: Color picker
summary: Sample a pixel anywhere on the screen and copy its hex value.
status: shipped
group: utilities
platforms: [windows, macos]
code:
  - src-tauri/src/picker.rs
  - src-tauri/src/capture.rs
  - src-tauri/src/commands/picker.rs
  - src-tauri/src/commands/capture.rs
  - src-tauri/src/permissions.rs
  - src/picker/**
  - src/settings/PermissionsSection.vue
---

Type `pick color`, `color picker` or `eyedropper` and press **Enter**. Zephyr freezes the screen. Move the pointer to see a magnified view of the pixel and its hex value.

## Keys

| Key or mouse action | Action             |
| ------------------- | ------------------ |
| Arrow keys          | Move one pixel     |
| Shift + arrow key   | Move ten pixels    |
| Enter or left-click | Copy the hex value |
| Esc or right-click  | Cancel             |

## Settings

Assign a hotkey in **Settings → Shortcuts**. On macOS, the picker samples the main display and needs **Screen Recording** permission. Check **Settings → Permissions** if it won’t start.

Already have a color value? Use [Colors](/features/colors) to convert it or compare shades.

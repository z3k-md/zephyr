---
title: Now playing
summary: Pause music, skip a track or change the player’s volume without switching apps.
status: shipped
group: utilities
platforms: [windows, macos]
since: 2.6.0
code:
  - src-tauri/src/nowplaying/**
  - src-tauri/src/commands/media.rs
  - src/bar/NowPlayingStrip.vue
  - src/bar/nowPlaying.ts
---

When a supported player is active, the current track appears at the end of the search field and in the footer. Click the track for playback controls or right-click to bring the player to the front.

## Keys

| Shortcut         | Action                                         |
| ---------------- | ---------------------------------------------- |
| Ctrl + Space     | Play or pause from anywhere in the bar         |
| Ctrl + Shift + ← | Go to the previous track when the bar is empty |
| Ctrl + Shift + → | Go to the next track when the bar is empty     |

Scroll over the track to adjust the player’s volume. On Windows this changes the app’s [mixer level](/features/sound). On macOS it works with players that expose their own volume control.

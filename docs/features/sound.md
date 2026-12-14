---
title: Sound
summary: Adjust volume for individual Windows apps, mute them or switch output devices.
status: shipped
group: utilities
platforms: [windows]
since: 2.11.0
code:
  - src-tauri/src/audio.rs
  - src-tauri/src/volume_keys.rs
  - src-tauri/src/keyhook.rs
  - src-tauri/src/commands/sound.rs
  - src/bar/Sound*.vue
  - src/bar/MixerRow.vue
  - src/bar/SpeakerIcon.vue
  - src/bar/mixer.ts
  - src/osd/**
---

Type `vol`, `mixer` or `sound` and press **Enter**. The first row controls the main output. Each app below it has a live meter so you can tell which one is making sound.

## Keys

| Key               | Action                                               |
| ----------------- | ---------------------------------------------------- |
| ↑ or ↓            | Choose the main output or an app                     |
| ← or →            | Lower or raise the volume. Hold Shift for 10% steps. |
| M, Space or Enter | Mute or unmute                                       |
| 1–9               | Set the volume to 10% through 90%                    |
| 0                 | Set the volume to 100%                               |
| Tab               | Switch to the next output device                     |
| Ctrl + K          | Show more actions                                    |
| Esc               | Return to the bar                                    |

## Settings

In **Settings → Sound**, enable **Volume keys show Zephyr’s overlay** to replace the Windows volume display. Choose where the overlay appears. When the bar is open, it shows the levels instead.

Hold **Alt** and press a volume key to choose an app. The volume keys adjust that app until the overlay fades, then return to the main output.

On a Mac, try [Now playing](/features/now-playing) for supported music players.

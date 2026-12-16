---
title: Sound
summary: Mix your apps on fixed channels, move apps between them, mute them or switch output devices.
status: shipped
group: utilities
platforms: [windows]
since: 2.11.0
code:
  - src-tauri/src/audio.rs
  - src-tauri/src/mixer.rs
  - src-tauri/src/volume_keys.rs
  - src-tauri/src/keyhook.rs
  - src-tauri/src/commands/sound.rs
  - src/bar/Sound*.vue
  - src/bar/MixerRow.vue
  - src/bar/SpeakerIcon.vue
  - src/bar/mixer.ts
  - src/osd/**
---

Type `vol`, `mixer` or `sound` and press **Enter**. The Sound view is a mixing desk of **channels**: fixed slots that keep their place and their number, whatever is playing. A new install starts with four:

1. **Master**, the output device
2. **Chrome**
3. **Discord**
4. **Other**, every app no channel names

A channel's level is its loudest app's. Moving it sets every app in it to that level. Each channel has a live meter, so you can tell which one is making sound.

## Keys

| Key          | Action                                                             |
| ------------ | ------------------------------------------------------------------ |
| ← or →       | Choose a channel                                                   |
| ↑ or ↓       | Raise or lower it. Hold Shift (or use Page Up/Down) for 10% steps. |
| 1–9          | Jump to channel 1–9                                                |
| M or Space   | Mute or unmute                                                     |
| Alt + ← or → | Move the channel left or right, so it takes another number         |
| Enter        | Pick up the channel's apps to move them                            |
| Tab          | Switch to the next output device                                   |
| Ctrl + K     | Show more actions, such as removing a channel                      |
| Esc          | Return to the bar                                                  |

## Moving apps between channels

Press **Enter** on a channel, or click an app under it, to pick up one of its apps. Then:

| Key    | Action                                |
| ------ | ------------------------------------- |
| ↑ or ↓ | Pick another app in the channel       |
| ← or → | Move the app to the channel beside it |
| 1–9    | Move the app to that channel          |
| N      | Give the app a channel of its own     |
| Esc    | Done                                  |

With the mouse, drag an app onto another channel, or onto **New channel**. Apps are matched by program name, so an app stays in its channel after it updates.

## Settings

In **Settings → Sound**, enable **Volume keys show Zephyr’s overlay** to replace the Windows volume display. Choose where the overlay appears. When the bar is open, it shows the channels instead.

Hold **Alt** and press a volume key to step through the channels, always in the same order. The volume keys adjust the channel you pick until the overlay fades, then return to Master.

On a Mac, try [Now playing](/features/now-playing) for supported music players.

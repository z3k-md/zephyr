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
  - src/components/SpeakerIcon.vue
  - src/bar/mixer*.ts
  - src/bar/pointer.ts
  - src/bar/columns*.ts
  - src/osd/**
---

Type `vol`, `mixer` or `sound` and press **Enter**. The Sound view is a mixing desk of **channels**: fixed slots that keep their place and their number, whatever is playing. A new install starts with four:

1. **Master**, the output device
2. **Chrome**
3. **Discord**
4. **Other**, every app no channel names

A channel's level is its loudest app's. Moving it sets every app in it to that level. Each channel has a live meter, so you can tell which one is making sound.

## Keys

Each channel has its own column of keys, so you never need to select a channel first. The keys appear under each fader.

| Channel | Up  | Down | Mute |
| ------- | --- | ---- | ---- |
| 1       | Q   | A    | Z    |
| 2       | W   | S    | X    |
| 3       | E   | D    | C    |
| 4       | R   | F    | V    |
| 5–9     | T–O | G–L  | B–.  |

Hold **Shift** for 10% steps. The keys stay in the same places on any keyboard layout.

| Key          | Action                                                              |
| ------------ | ------------------------------------------------------------------- |
| /            | Find an open app to move to another channel                         |
| ← or →       | Choose a channel                                                    |
| ↑ or ↓       | Raise or lower the chosen channel                                   |
| Space        | Mute or unmute the chosen channel                                   |
| Alt + ← or → | Move the chosen channel left or right, changing its number and keys |
| Enter        | Pick up the chosen channel's apps to move them                      |
| Tab          | Switch to the next output device                                    |
| Ctrl + K     | Show more actions, such as removing a channel                       |
| Esc          | Return to the bar                                                   |

## Moving apps between channels

Press **/** and type part of an app's name. Then press a channel's number to send the app there, or **Enter** to pick it up.

You can also pick up an app by pressing **Enter** on its channel, or by clicking it. The channels that can take it show their numbers. Then:

| Key    | Action                                |
| ------ | ------------------------------------- |
| ↑ or ↓ | Pick another app in the channel       |
| ← or → | Move the app to the channel beside it |
| 2–9    | Move the app to that channel          |
| N      | Give the app a channel of its own     |
| Esc    | Done                                  |

With the mouse, drag an app onto another channel, or onto **New channel**. Apps are matched by program name, so an app stays in its channel after it updates.

## Settings

In **Settings → Sound**, enable **Volume keys show Zephyr’s overlay** to replace the Windows volume display. Choose where the overlay appears. When the bar is open, it shows the channels instead.

Hold **Alt** and press a volume key to step through the channels, always in the same order. The volume keys adjust the channel you pick until the overlay fades, then return to Master.

On a Mac, try [Now playing](/features/now-playing) for supported music players.

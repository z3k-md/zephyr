---
title: Voice
summary: Hold a shortcut and speak into the bar, or dictate into any app.
status: shipped
group: bar
platforms: [windows, macos]
code:
  - src-tauri/src/voice/**
  - src-tauri/src/commands/voice.rs
  - src-tauri/src/dictate_window.rs
  - src/bar/useVoice.ts
  - src/bar/useVoice.test.ts
  - src/bar/voice.ts
  - src/bar/voice.test.ts
  - src/bar/voiceHold.ts
  - src/bar/voiceHold.test.ts
  - src/dictate/**
---

Turn it on in Settings > Voice, which downloads the speech model (about 750 MB). Hold the voice shortcut and speak; letting go leaves the words in the bar for Enter unless you lead or trail with `search`, `ask`, `open` or `cancel`. A spoken scope word first, like `file` or `note`, narrows the query the same as typing `!` prefixes.

Spoken scope words (`app`, `files`, `bookmark`, `setting`, `clipboard`, `note`, `emoji`, `shell`) become the same `!` prefixes as typing. Trailing `go` and `enter` run on release; they are recognized only at the end. The hotkey works only once the model is installed.

## Dictation

The dictate shortcut types into whatever app you're in, without opening the bar. Hold it and speak, then let go to insert the words. For longer dictation, tap it once to keep listening, then press the shortcut again (or Enter, on Windows) when you're done. A pill at the bottom of the screen shows the words so far, growing to six lines before older ones scroll away, and never takes focus or blocks clicks.

- Say `new line` or `new paragraph` for line breaks. Command words like `search` are ignored here.
- The words are pasted, and what was on the clipboard is put back right after. Each dictation is also kept in clipboard history when history is on.
- If another window is in front when you finish, the words are copied instead of pasted.
- A dictation can run up to 10 minutes. Tapped dictation stops by itself after a minute without speech.
- Apps running as administrator don't accept the paste unless Zephyr runs as administrator too.

## Keys

| Windows        | macOS               | Does                                         |
| -------------- | ------------------- | -------------------------------------------- |
| Ctrl+Alt+Space | Control+Shift+Space | Hold to talk into the bar; release to finish |
| Ctrl+Alt+D     | Control+Option+D    | Hold to dictate, or tap to keep listening    |
| Enter          |                     | Inserts a dictation (Windows)                |
| Esc            |                     | Cancels a dictation (Windows)                |

While holding the voice shortcut, the bar shows the transcription.

## Settings

Settings > Voice: enable voice input, record the bar and dictate shortcuts, download or remove the model.

## Privacy

The mic is on only while a shortcut is held, or between the two presses of a tapped dictation. Speech is recognized on this computer, and audio is never saved or sent anywhere.

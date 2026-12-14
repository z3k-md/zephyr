---
title: Voice
summary: Speak a query into the bar or dictate text directly into the app you’re using.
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

Turn on **Voice input** in **Settings → Voice**. Zephyr downloads the speech model (661 MB) and any required runtime files. Wait for the download to finish before using either shortcut.

## Keys

| Windows            | macOS                   | Action                                    |
| ------------------ | ----------------------- | ----------------------------------------- |
| Ctrl + Alt + Space | Control + Shift + Space | Hold to speak into the bar                |
| Ctrl + Alt + D     | Control + Option + D    | Hold to dictate, or tap to keep listening |

## Speak into the bar

Hold the voice shortcut while you talk. The bar shows the words as you speak. Normally, releasing the keys leaves the text ready to edit. Press **Enter** when you’re satisfied.

- Say **“files budget”** to search file names. Other spoken [scopes](/features/scopes) include **app**, **bookmark**, **setting**, **clipboard**, **note**, **emoji** and **shell**.
- Say **“open Calculator”** or **“Calculator go”** to run the first row on release. **Go** and **enter** work only at the end.
- Say **“search hiking trails”** for Google or **“ask how tides work”** for Google’s AI Mode. **Search**, **google**, **ask** and **open** also work at the end of a phrase.
- Say **“cancel”** on its own or at the end to discard the query.

## Dictation

Place the cursor where you want the text. Hold the dictation shortcut, speak and release to insert it. For longer passages, tap once to start and again to finish. On Windows, **Enter** finishes and **Esc** cancels.

A small overlay previews up to six lines without taking focus. Say **“new line”** or **“new paragraph”** for line breaks. Bar commands such as “search” are ordinary words in dictation.

Each recording can last up to ten minutes. Hands-free dictation stops after a minute of silence. If you switch windows before finishing, Zephyr copies the text instead of pasting it. Windows also prevents pasting into an elevated app unless Zephyr has the same privileges.

## Settings

In **Settings → Voice**, change either shortcut, turn voice input off or remove the model.

## Privacy

Zephyr listens only during an active voice session. It recognizes speech on your computer without saving or uploading the audio. A spoken web search still sends the resulting text to Google.

After pasting a dictation, Zephyr restores your previous clipboard contents. If [clipboard history](/features/clipboard) is on, it also keeps the dictated text there.

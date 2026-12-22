# Zephyr

A desktop bar you summon over any app to launch, search, calculate and run small utilities. These are the words the app and its code use for its own concepts.

## Language

### The bar

**Bar**:
The window you summon over whatever app is in front, type or speak into, and run a **Row** from.
_Avoid_: launcher, palette, main window

**Summon**:
Bringing the **Bar** up, by its shortcut or by anything else that opens it.
_Avoid_: open, activate, invoke

**Row**:
One thing the **Bar** offers for the current text: an app, a file, an answer, a command.
_Avoid_: result, item, suggestion

**Lineup**:
The **Rows** on offer for the current text, which one is selected, and what Enter would do with it.
_Avoid_: results, result list

**Reading**:
What the **Bar** takes a piece of text to be (a **Scope**, a link, a question, free text), which settles the leading **Row** and what plain Enter does.
_Avoid_: parse, intent

**Scope**:
A search narrowed to one kind of **Row**, such as files or notes, whether typed, spoken or picked.
_Avoid_: filter, mode, bang

**View**:
A full page inside the **Bar** for one utility, such as clipboard history, Sound or the shell.
_Avoid_: screen, panel, mode

**Workspace**:
A **View** that sticks, the typing test or the Shell: every **Summon** lands back in it until Esc leaves. Esc to the main **Bar** parks it, and a second Esc there forgets it.
_Avoid_: mode, sticky view

**Alias**:
A short word typed in the **Bar** that stands for an app, a command, a **View** or a **Scope**.
_Avoid_: keyword, abbreviation

### Windows

**Overlay**:
A small window that shows over the app in front without taking its focus, then goes away by itself.
_Avoid_: popup, flyout, toast, OSD

**Volume overlay**:
The **Overlay** that shows a **Channel**'s level when a volume key is pressed.
_Avoid_: OSD, flyout

**Channel**:
A fixed, numbered slot in the Sound **View** that one level moves: Master (the output device), a set of apps, or Other (every app no channel names). Channel n keeps digit n and its column of keys (Q/A/Z for the first), and would be knob n on a hardware mixer.
_Avoid_: group, session, slot, bus

**Clipboard cycler**:
The **Overlay** that steps through **Clipboard history** while Ctrl stays held after a copy.
_Avoid_: clipboard popup, clip switcher

**Pill**:
The **Overlay** that shows a **Dictation**'s words as they are heard.
_Avoid_: dictation window, bubble

**App window**:
A window a person works in: Settings, setup, or a note.
_Avoid_: dialog, secondary window

### Voice

**Hold**:
One use of voice, from the shortcut going down to the words landing: talking into the **Bar**, or a **Dictation**.
_Avoid_: session, recording, utterance

**Dictation**:
A **Hold** whose words are typed into the app in front instead of the **Bar**.
_Avoid_: transcription, voice typing

**Latch**:
A **Dictation** started by a tap, which keeps listening until the shortcut is pressed again.
_Avoid_: toggle, lock

**Paste target**:
The app that was in front when a **Dictation** began, and so where its words belong.
_Avoid_: anchor, destination

### Shortcuts and settings

**Slot**:
One of Zephyr's own global shortcuts: summon, clipboard, notes, voice and dictate.
_Avoid_: built-in hotkey, system shortcut

**Binding**:
A hotkey or **Alias** a person gives to a command, app, bookmark, setting or launch group.
_Avoid_: mapping, custom shortcut

**Clash**:
Two shortcuts wanting the same keys while both are in use.
_Avoid_: conflict, collision

**Snapshot**:
The saved settings as one whole, as a window holds them at a moment.
_Avoid_: state, config

### Clipboard and calendar

**Clipboard history**:
Everything copied, kept so it can be searched and pasted again.
_Avoid_: clips, clipboard log

**Own write**:
A copy Zephyr itself put on the clipboard, which **Clipboard history** does not record a second time.
_Avoid_: self copy, internal write

**Feed**:
A calendar a person subscribes to by its secret link.
_Avoid_: calendar source, subscription

**Agenda**:
Today's events from every **Feed**, as the **Bar** shows them.
_Avoid_: schedule, event list

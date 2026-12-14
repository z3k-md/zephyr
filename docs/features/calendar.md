---
title: Calendar
summary: See today’s and tomorrow’s meetings in the bar and open a call with Enter.
status: shipped
group: utilities
platforms: [windows, macos]
code:
  - src-tauri/src/calendar/**
  - src-tauri/src/commands/calendar.rs
  - src/bar/calendar.ts
  - src/bar/calendar.test.ts
  - src/bar/useCalendar.ts
  - src/settings/CalendarSection.vue
---

Connect an iCal feed in **Settings → Calendar**, then type `agenda` or `cal today`. Use **↑** and **↓** to select a meeting. **Enter** opens its join link. If the event has no link, Zephyr copies the event details instead.

## Find a meeting

- Type `cal tomorrow` to plan the next day.
- Type `cal` or `calendar` to see today’s events below matches such as Calculator or the Calendar app.
- Check the footer for the next meeting within 15 minutes. A meeting can appear first in the empty bar from 10 minutes before it starts until 5 minutes after.

## Settings

Add a name and a feed URL for each calendar. Use Google Calendar’s **Secret address in iCal format**, an Outlook published ICS link or an iCloud public calendar link. You can rename, reorder or remove feeds in **Settings → Calendar**.

## Privacy

Treat the feed URL like a password. Zephyr stores it in the system keychain (Credential Manager on Windows) and doesn’t display it again. Only the name, color and order go in your settings file.

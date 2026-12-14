---
title: Launch groups
summary: Open a set of apps, links and folders together with one name or hotkey.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.8.0
code:
  - src-tauri/src/launch_groups.rs
  - src/settings/LaunchGroupsSection.vue
  - src/settings/AppPicker.vue
---

For example, create a group called **Writing** with your editor, drafts folder and a link to your style guide. When you run it, Zephyr brings any apps that are already running to the front.

## Create a group {#settings}

1. Go to **Settings → Launch groups** and name a new group.
2. Search for an app or add a link or folder. Add at least one item before leaving the page. Zephyr discards empty groups.
3. Optionally, record a global hotkey so you can run the group without summoning the bar.

## Run or edit a group {#keys}

Type the group name in the bar and press **Enter**. To remove an item later, select it in the group’s settings and press **Delete**.

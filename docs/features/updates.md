---
title: Updates
summary: Choose stable or nightly builds and decide when to install a downloaded update.
status: shipped
group: bar
platforms: [windows, macos]
since: 1.3.0
code:
  - src-tauri/src/updater.rs
  - src-tauri/src/commands/updates.rs
  - src/update/**
gaps:
  - Authenticode signing for the Windows installer
---

Zephyr checks for updates five seconds after launch and when you summon the bar, at most once every three minutes. A notification shows the download progress. Installation starts after a five-second countdown unless you choose **Later**.

- **Install now** skips the countdown.
- **Later** leaves an update button in the bar. When you’re ready, select it to download the update again and install it.

## Settings

Open **Settings → About** to see the installed version, select **Check for updates** or change **Update channel**. The tray menu also offers **Check for updates**.

**Stable** follows published releases. **Nightly** includes changes from the `develop` branch on days it changes. Switching back to Stable keeps your nightly build until a newer stable version is available.

## How it works

Zephyr reads `latest.json` from GitHub Releases or the equivalent nightly manifest. It verifies every download against the updater signing key, including downloads you deferred. This signature is separate from the Windows installer signature that [SmartScreen checks on first install](/guide/install#windows).

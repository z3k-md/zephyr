---
title: Sync
summary: Sign in and approve your computers. Zephyr doesn’t transfer notes or clipboard history between them yet.
status: partial
group: account
platforms: [windows, macos]
since: 2.5.0
code:
  - src-tauri/src/sync/**
  - src-tauri/src/commands/sync.rs
  - src/settings/SyncSection.vue
  - src/bar/DeviceCard.vue
  - src/bar/useDevices.ts
  - supabase/**
gaps:
  - Transferring notes between devices
  - Sharing clipboard history between devices
---

In **Settings → Sync**, sign in with Google in your browser. Zephyr creates the keys for end-to-end encryption and a recovery key. Keep the recovery key somewhere safe.

## Approve another computer

Sign in on the new computer. A request with a short code appears on a computer you’ve already approved. Check the code and approve only requests you started. You can respond in the bar or in **Settings → Sync**.

## Keys

| Windows  | macOS | Action on the request |
| -------- | ----- | --------------------- |
| Ctrl + Y | ⌘ + Y | Approve the computer  |
| Ctrl + N | ⌘ + N | Deny the request      |

## Settings

Use **Settings → Sync** to review approved devices, revoke a device, manage your recovery key or sign out.

## Sign-in

Google’s account screen may name the Supabase project. Google sends you to Supabase’s callback, which passes a one-time authorization code to Zephyr on `127.0.0.1` using PKCE.

The other zee.md apps share the Google OAuth client but use [auth.zee.md](https://github.com/z3k-md/auth). That redirect only forwards to zee.md and local development servers. Keep the Supabase callback registered for Zephyr.

## Privacy

The server stores device public keys, metadata and a separate encrypted copy of the account key for each approved device. It doesn’t store the account key or recovery key in plain text. Zephyr handles sync requests in Rust so the webview never receives the access token.

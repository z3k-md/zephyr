---
title: Network
summary: Check whether a slow connection starts at your router, on the internet or during a DNS lookup.
status: shipped
group: utilities
platforms: [windows, macos]
since: 2.10.0
code:
  - src-tauri/src/net/dns.rs
  - src-tauri/src/net/metrics.rs
  - src-tauri/src/net/mod.rs
  - src-tauri/src/net/platform.rs
  - src-tauri/src/commands/net.rs
  - src/bar/Network*.vue
  - src/bar/network*.ts
---

Type `ping` or `network` and press **Enter**. You can also select a connection warning in the footer. Charts refresh every second while the view is open. Hover over the chart or use **←** and **→** to see exact readings. The chart grows to show up to 15 minutes of activity.

## Read the charts

- **Router** shows the delay between your computer and your local router.
- **Internet** shows how long a round trip to an external address takes.
- **DNS** shows how long it takes to look up a domain name.

The solid line shows the median, or middle reading. The dashed line shows the 95th percentile (P95). That means 95% of readings were at or below that value. The traffic chart uses the same timeline so you can check whether delays coincided with downloads or uploads. Packet loss counts requests that didn’t get a response.

To measure download and upload speeds, run a [speed test](/features/speed-test).

## Keys

Press **Ctrl + K** on Windows or **⌘ + K** on macOS for actions. **Esc** cancels a running speed test. Otherwise it returns to the bar.

## Settings

**Settings → Network → Watch connection** checks your router and `1.1.1.1` once a second. Monitoring uses about 1 MB per hour. You can run a speed test and see the last result here even if monitoring is off.

---
title: Speed test
summary: Measure download and upload speeds and see how much your connection slows down when it’s busy.
status: shipped
group: utilities
platforms: [windows, macos]
since: 2.10.0
code:
  - src-tauri/src/net/speed.rs
  - src/speedTest.ts
  - src/components/SpeedPanel.vue
  - src/components/speedPanel.css
---

Type `speed test` and select **Run speed test**, or start it from [Network](/features/network). The test uses Cloudflare and takes about 15 seconds. **One test can transfer up to 250 MB**, so check your data allowance on a metered connection.

## Read the result

Download and upload speeds tell you how quickly you can receive and send data. The extra delay while the connection is busy is called **bufferbloat**. A large increase can help explain why a call stutters during a download even when the speed looks good.

## Stop a test {#keys}

Press **Esc** to cancel while the test is running.

## Settings

**Settings → Network** shows the last result and lets you start another test. Completed tests also appear on the Network timeline. **Watch connection** controls ongoing monitoring, not the speed test.

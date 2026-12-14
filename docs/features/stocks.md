---
title: Stocks and crypto
summary: Look up a stock or cryptocurrency and explore its price chart from Yahoo Finance.
status: shipped
group: bar
platforms: [windows, macos]
since: 2.11.0
code:
  - src-tauri/src/stocks.rs
  - src-tauri/src/commands/stocks.rs
  - src/bar/TickerCard.vue
  - src/bar/ticker.ts
  - src/bar/ticker.test.ts
  - src/bar/useTickerCard.ts
---

Type `TSLA` for a stock, or `eth`, `btc` or `bitcoin` for a cryptocurrency. If the symbol also matches something else, try `$aapl` or `aapl stock` to make the request explicit.

The card shows the price, change and chart when no other answer takes the top row. It refreshes about every 30 seconds while visible. Each new symbol starts with a one-day chart.

## Keys

| Key                             | Action                                                  |
| ------------------------------- | ------------------------------------------------------- |
| Tab or Shift + Tab              | Move between one day, five days, one month and one year |
| Ctrl + Enter (⌘ + Enter on Mac) | Open the full quote on Yahoo Finance                    |
| Enter                           | Run the selected search row, not a copy action          |

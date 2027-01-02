---
title: Weather
summary: Check current conditions, the next 48 hours and a four-day outlook from Open-Meteo.
status: shipped
group: utilities
platforms: [windows, macos]
since: 2.9.0
code:
  - src-tauri/src/weather.rs
  - src-tauri/src/commands/weather.rs
  - src/bar/Weather*.vue
  - src/bar/FooterWeather.vue
  - src/bar/weather.ts
  - src/bar/weather.test.ts
  - src/bar/useWeatherCard.ts
  - src/settings/WeatherSection.vue
---

Type `weather` to see the forecast for where you are, or for the city you picked in Settings. To check another city, put its name before or after the command: `weather raleigh nc` or `stockholm sweden weather`.

## Keys

Press **Tab** to step forward an hour or **Shift + Tab** to go back. Each hour shows the chance of rain. For the full forecast, press **Ctrl + Enter** on Windows or **⌘ + Enter** on macOS.

## Settings

Weather follows your current location by default, estimated from your IP address and checked about once an hour. To pin a city instead, search for it in **Settings → Weather**; **Use my location** goes back to following you. Turn off **Locate by IP address** to show weather only for a city you pick. Choose Fahrenheit or Celsius. When a forecast is available, you can also open it from the footer.

//! Weather for the footer and the "weather" card, from Open-Meteo, which
//! needs no key. A background thread fetches it at start and every 30 minutes after, never
//! on summon, and the last reply is kept in the app's data folder so the bar has it at once
//! after a restart. The place is the one set in Settings, or else where the computer's IP
//! address says it is (asked about once an hour, unless Settings turns that off).
//!
//! Everything is metric here; the bar converts for the locales that use °F.

use std::path::PathBuf;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::state::AppState;
use crate::util::now_ms;

const REFRESH_MS: u64 = 30 * 60 * 1000;
/// After a failed fetch (offline, asleep), the next try.
const RETRY_MS: u64 = 5 * 60 * 1000;
/// How long the IP address's place counts as where the computer is. Short, so a laptop that
/// travels gets the weather where it landed.
const IP_PLACE_MS: u64 = 60 * 60 * 1000;

/// A place weather is for: a city picked in Settings, or where the IP address says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    pub name: String,
    /// State or province, when there is one.
    pub region: String,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl Place {
    /// By name: the services put the same city at slightly different coordinates.
    fn same_city(&self, other: &Place) -> bool {
        (&self.name, &self.region, &self.country) == (&other.name, &other.region, &other.country)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Forecast {
    pub place: Place,
    /// When it was fetched, in ms since the epoch.
    pub fetched_at: u64,
    /// The place's offset from UTC, so days and hours read in its own time.
    pub utc_offset_seconds: i64,
    pub current: Current,
    /// The next 48 hours, from the current one.
    pub hourly: Vec<Hour>,
    /// Today and the next six days.
    pub daily: Vec<Day>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Current {
    /// °C.
    pub temperature: f64,
    pub feels_like: f64,
    /// A WMO weather code.
    pub code: u8,
    /// km/h.
    pub wind: f64,
    pub is_day: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Hour {
    /// Seconds since the epoch.
    pub time: i64,
    pub temperature: f64,
    pub code: u8,
    /// Chance of rain or snow, 0–100.
    pub precipitation: u8,
    pub is_day: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Day {
    /// Midnight at the place, in seconds since the epoch.
    pub time: i64,
    pub code: u8,
    pub high: f64,
    pub low: f64,
    pub precipitation: u8,
    pub uv: f64,
}

/// What's kept between runs.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Cache {
    forecast: Option<Forecast>,
    /// Where the IP address put the computer, and when that was asked.
    ip_place: Option<Place>,
    ip_place_at: u64,
}

/// Whether a fetch asked where the IP address is, and how that went.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lookup {
    NotAsked,
    Found,
    Failed,
}

/// What a fetch came back with.
struct Fetched {
    /// The place it was for; none when that isn't known.
    place: Option<Place>,
    lookup: Lookup,
    forecast: Result<Forecast, String>,
}

impl Cache {
    /// Keeps a newly found place, whether or not its forecast came too. True if it was new.
    fn keep_place(&mut self, fetched: &Fetched, now: u64) -> bool {
        let found = fetched.lookup == Lookup::Found;
        if found {
            self.ip_place = fetched.place.clone();
            self.ip_place_at = now;
        }
        found
    }

    /// Takes the new forecast. Without one, the last stays only if it's for the same city:
    /// another place's weather isn't the weather asked for. True if what shows changed.
    fn keep_forecast(&mut self, fetched: Fetched) -> bool {
        match fetched.forecast {
            Ok(forecast) => {
                self.forecast = Some(forecast);
                true
            }
            Err(err) => {
                log::warn!("weather: {err}");
                let elsewhere = self.forecast.as_ref().is_some_and(|last| {
                    !fetched
                        .place
                        .is_some_and(|place| place.same_city(&last.place))
                });
                if elsewhere {
                    self.forecast = None;
                }
                elsewhere
            }
        }
    }
}

struct Shared {
    cache: Cache,
    file: PathBuf,
    /// Set when the place changes, so the thread fetches at once.
    stale: bool,
}

static SHARED: OnceLock<(Mutex<Shared>, Condvar)> = OnceLock::new();

/// Loads the last forecast and starts the thread that keeps it fresh.
pub fn start(app: &AppHandle, dir: PathBuf) {
    let file = dir.join("weather.json");
    let cache = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let shared = Shared {
        cache,
        file,
        stale: false,
    };
    if SHARED.set((Mutex::new(shared), Condvar::new())).is_err() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || run(app));
}

/// The last forecast, if there is one.
pub fn latest() -> Option<Forecast> {
    let (shared, _) = SHARED.get()?;
    shared.lock().ok()?.cache.forecast.clone()
}

/// The place changed in Settings: fetch for it now.
pub fn refresh() {
    if let Some((shared, wake)) = SHARED.get()
        && let Ok(mut shared) = shared.lock()
    {
        shared.stale = true;
        wake.notify_one();
    }
}

fn run(app: AppHandle) {
    let Some((shared, wake)) = SHARED.get() else {
        return;
    };
    let mut last_try = 0u64;
    // The last IP lookup failed, so the forecast may be for where the computer used to be.
    let mut lookup_failed = false;
    loop {
        // Taken before the settings are read, so a change made during a fetch is seen after it.
        let forced = match shared.lock() {
            Ok(mut guard) => std::mem::take(&mut guard.stale),
            Err(_) => return,
        };
        let (chosen, by_ip) = app
            .state::<AppState>()
            .snapshot()
            .map(|persisted| (persisted.weather_place.clone(), persisted.weather_by_ip))
            .unwrap_or((None, true));
        // No city picked and locating by IP turned off: nothing to fetch, and the place the
        // IP address gave is forgotten. It waits for Settings to change that.
        if chosen.is_none() && !by_ip {
            let Ok(mut guard) = shared.lock() else { return };
            if guard.cache.forecast.is_some() || guard.cache.ip_place.is_some() {
                guard.cache = Cache::default();
                save(&guard);
                let _ = app.emit("weather", None::<Forecast>);
            }
            drop(wake.wait_while(guard, |shared| !shared.stale));
            continue;
        }
        let (due, cache) = {
            let Ok(guard) = shared.lock() else { return };
            let fetched = guard
                .cache
                .forecast
                .as_ref()
                .map(|forecast| forecast.fetched_at)
                .unwrap_or(0);
            let now = now_ms();
            let due = forced
                || (now.saturating_sub(last_try) >= RETRY_MS
                    && (lookup_failed || now.saturating_sub(fetched) >= REFRESH_MS));
            (due, guard.cache.clone())
        };
        if due {
            last_try = now_ms();
            let fetched = tauri::async_runtime::block_on(fetch_for(chosen, &cache));
            lookup_failed = fetched.lookup == Lookup::Failed;
            if let Ok(mut guard) = shared.lock() {
                let moved = guard.cache.keep_place(&fetched, now_ms());
                // Settings changed meanwhile: this forecast is for the old choice, and the
                // next time round fetches for the new one at once.
                let shown = !guard.stale && guard.cache.keep_forecast(fetched);
                if moved || shown {
                    save(&guard);
                }
                if shown {
                    let _ = app.emit("weather", &guard.cache.forecast);
                }
            }
        }
        // A minute at a time, so waking from sleep catches up soon after.
        if let Ok(guard) = shared.lock() {
            let _ = wake.wait_timeout_while(guard, Duration::from_secs(60), |shared| !shared.stale);
        }
    }
}

fn save(shared: &Shared) {
    match serde_json::to_vec(&shared.cache) {
        Ok(bytes) => {
            if let Err(err) = crate::util::write_atomic(&shared.file, &bytes) {
                log::warn!("weather: couldn't save: {err}");
            }
        }
        Err(err) => log::warn!("weather: {err}"),
    }
}

/// The forecast for the chosen place, or for where the IP address says.
async fn fetch_for(chosen: Option<Place>, cache: &Cache) -> Fetched {
    let client = client();
    let fresh = now_ms().saturating_sub(cache.ip_place_at) < IP_PLACE_MS;
    let (place, lookup) = match (chosen, &cache.ip_place) {
        (Some(place), _) => (Ok(place), Lookup::NotAsked),
        (None, Some(place)) if fresh => (Ok(place.clone()), Lookup::NotAsked),
        (None, known) => located(ip_place(client).await, known.as_ref()),
    };
    match place {
        Ok(place) => Fetched {
            forecast: forecast(client, place.clone()).await,
            place: Some(place),
            lookup,
        },
        Err(err) => Fetched {
            place: None,
            lookup,
            forecast: Err(err),
        },
    }
}

/// The place to fetch for after a lookup. One that fails falls back to the last place known:
/// most likely still right, and better than no weather. It's asked again after `RETRY_MS`.
fn located(asked: Result<Place, String>, known: Option<&Place>) -> (Result<Place, String>, Lookup) {
    match (asked, known) {
        (Ok(place), _) => (Ok(place), Lookup::Found),
        (Err(err), Some(known)) => {
            log::warn!("weather: {err}; using the last place known");
            (Ok(known.clone()), Lookup::Failed)
        }
        (Err(err), None) => (Err(err), Lookup::Failed),
    }
}

/// One client for every request, so its connections (and their TLS) are reused: a city search
/// that set up a new one each keystroke spent most of its time on the handshake.
fn client() -> &'static reqwest::Client {
    crate::util::http()
}

/// How long a weather request may take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The forecast for one place: the weather now, the next 48 hours and seven days.
async fn forecast(client: &reqwest::Client, place: Place) -> Result<Forecast, String> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}\
         &current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m,is_day\
         &hourly=temperature_2m,weather_code,precipitation_probability,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,uv_index_max\
         &forecast_days=7&forecast_hours=48&timezone=auto&timeformat=unixtime",
        place.latitude, place.longitude
    );
    let raw: Raw = client
        .get(url)
        .timeout(TIMEOUT)
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    Ok(raw.into_forecast(place, now_ms()))
}

/// Where the computer's IP address says it is: GeoJS, or ipapi.co when that can't say.
async fn ip_place(client: &reqwest::Client) -> Result<Place, String> {
    match geojs_place(client).await {
        Ok(place) => Ok(place),
        Err(err) => {
            log::warn!("weather: GeoJS: {err}; asking ipapi.co");
            ipapi_place(client).await
        }
    }
}

/// GeoJS's reply: coordinates come as text, and what it doesn't know is left out.
#[derive(Deserialize)]
struct GeoJs {
    city: Option<String>,
    region: Option<String>,
    country: Option<String>,
    latitude: Option<String>,
    longitude: Option<String>,
}

impl GeoJs {
    /// None without a city: the coordinates are then only the middle of the country.
    fn into_place(self) -> Option<Place> {
        Some(Place {
            name: self.city.filter(|city| !city.is_empty())?,
            region: self.region.unwrap_or_default(),
            country: self.country.unwrap_or_default(),
            latitude: self.latitude?.parse().ok()?,
            longitude: self.longitude?.parse().ok()?,
        })
    }
}

async fn geojs_place(client: &reqwest::Client) -> Result<Place, String> {
    let located: GeoJs = client
        .get("https://get.geojs.io/v1/ip/geo.json")
        .timeout(TIMEOUT)
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    located
        .into_place()
        .ok_or_else(|| "the IP lookup gave no city".into())
}

async fn ipapi_place(client: &reqwest::Client) -> Result<Place, String> {
    #[derive(Deserialize)]
    struct Located {
        city: Option<String>,
        region: Option<String>,
        country_name: Option<String>,
        latitude: Option<f64>,
        longitude: Option<f64>,
    }
    let located: Located = client
        .get("https://ipapi.co/json/")
        .timeout(TIMEOUT)
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    // As with GeoJS, coordinates without a city are only the middle of somewhere bigger.
    let (Some(name), Some(latitude), Some(longitude)) = (
        located.city.filter(|city| !city.is_empty()),
        located.latitude,
        located.longitude,
    ) else {
        return Err("the IP lookup gave no city".into());
    };
    Ok(Place {
        name,
        region: located.region.unwrap_or_default(),
        country: located.country_name.unwrap_or_default(),
        latitude,
        longitude,
    })
}

/// Opens the connection to the city search when its field is focused, so the first letters
/// typed don't wait on DNS and TLS (most of a cold search's second or so).
pub async fn warm() {
    let _ = client()
        .head("https://geocoding-api.open-meteo.com/v1/search")
        .timeout(TIMEOUT)
        .send()
        .await;
}

/// A city from the geocoder, with its country code for matching "stockholm se".
#[derive(Debug, Clone)]
struct Found {
    place: Place,
    country_code: String,
}

/// Cities whose name starts with `text`, for the Settings field.
pub async fn places(text: &str) -> Result<Vec<Place>, String> {
    let text = text.trim();
    if text.chars().count() < 2 {
        return Ok(Vec::new());
    }
    Ok(search(text)
        .await?
        .into_iter()
        .take(6)
        .map(|found| found.place)
        .collect())
}

/// The place typed in the bar: a city on its own ("raleigh"), or with its state, province or
/// country after it ("raleigh nc", "raleigh, north carolina", "stockholm sweden", "leeds uk").
async fn place_for(text: &str) -> Result<Option<Place>, String> {
    let words: Vec<&str> = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect();
    if words.join(" ").chars().count() < 2 {
        return Ok(None);
    }
    // The last words as where it is first, up to three ("south carolina", "united kingdom"):
    // a village called "San José Costa Rica" shouldn't beat San José in Costa Rica. A split
    // only counts when the place really is there, so "new york" still falls through.
    for split in (1..words.len())
        .rev()
        .filter(|split| words.len() - split <= 3)
    {
        let (city, qualifier) = (words[..split].join(" "), words[split..].join(" "));
        if city.chars().count() < 2 {
            continue;
        }
        if let Some(found) = search(&city)
            .await?
            .into_iter()
            .find(|found| is_in(found, &qualifier))
        {
            return Ok(Some(found.place));
        }
    }
    // Then the whole text as a city's name.
    Ok(search(&words.join(" "))
        .await?
        .into_iter()
        .next()
        .map(|found| found.place))
}

/// Whether `qualifier` names where a city is: its region or country, by name or code.
fn is_in(found: &Found, qualifier: &str) -> bool {
    let qualifier = qualifier.replace('.', "").to_lowercase();
    let qualifier = qualifier.as_str();
    let code = found.country_code.to_lowercase();
    let region = found.place.region.to_lowercase();
    region == qualifier
        || found.place.country.to_lowercase() == qualifier
        || code == qualifier
        || country_alias(qualifier) == Some(code.as_str())
        || REGIONS.iter().any(|(country, short, name)| {
            *short == qualifier && *country == code && *name == region
        })
}

/// States and provinces by their abbreviations, with their country: "nc" is North Carolina.
const REGIONS: &[(&str, &str, &str)] = &[
    ("us", "al", "alabama"),
    ("us", "ak", "alaska"),
    ("us", "az", "arizona"),
    ("us", "ar", "arkansas"),
    ("us", "ca", "california"),
    ("us", "co", "colorado"),
    ("us", "ct", "connecticut"),
    ("us", "de", "delaware"),
    ("us", "dc", "washington, d.c."),
    ("us", "fl", "florida"),
    ("us", "ga", "georgia"),
    ("us", "hi", "hawaii"),
    ("us", "id", "idaho"),
    ("us", "il", "illinois"),
    ("us", "in", "indiana"),
    ("us", "ia", "iowa"),
    ("us", "ks", "kansas"),
    ("us", "ky", "kentucky"),
    ("us", "la", "louisiana"),
    ("us", "me", "maine"),
    ("us", "md", "maryland"),
    ("us", "ma", "massachusetts"),
    ("us", "mi", "michigan"),
    ("us", "mn", "minnesota"),
    ("us", "ms", "mississippi"),
    ("us", "mo", "missouri"),
    ("us", "mt", "montana"),
    ("us", "ne", "nebraska"),
    ("us", "nv", "nevada"),
    ("us", "nh", "new hampshire"),
    ("us", "nj", "new jersey"),
    ("us", "nm", "new mexico"),
    ("us", "ny", "new york"),
    ("us", "nc", "north carolina"),
    ("us", "nd", "north dakota"),
    ("us", "oh", "ohio"),
    ("us", "ok", "oklahoma"),
    ("us", "or", "oregon"),
    ("us", "pa", "pennsylvania"),
    ("us", "ri", "rhode island"),
    ("us", "sc", "south carolina"),
    ("us", "sd", "south dakota"),
    ("us", "tn", "tennessee"),
    ("us", "tx", "texas"),
    ("us", "ut", "utah"),
    ("us", "vt", "vermont"),
    ("us", "va", "virginia"),
    ("us", "wa", "washington"),
    ("us", "wv", "west virginia"),
    ("us", "wi", "wisconsin"),
    ("us", "wy", "wyoming"),
    ("ca", "ab", "alberta"),
    ("ca", "bc", "british columbia"),
    ("ca", "mb", "manitoba"),
    ("ca", "nb", "new brunswick"),
    ("ca", "nl", "newfoundland and labrador"),
    ("ca", "ns", "nova scotia"),
    ("ca", "on", "ontario"),
    ("ca", "pe", "prince edward island"),
    ("ca", "qc", "quebec"),
    ("ca", "sk", "saskatchewan"),
    ("au", "nsw", "new south wales"),
    ("au", "vic", "victoria"),
    ("au", "qld", "queensland"),
    ("au", "wa", "western australia"),
    ("au", "sa", "south australia"),
    ("au", "tas", "tasmania"),
    ("au", "act", "australian capital territory"),
];

/// Everyday names for countries the geocoder names otherwise: "uk" is GB.
fn country_alias(name: &str) -> Option<&'static str> {
    Some(match name {
        "usa" | "america" | "united states of america" => "us",
        "uk" | "britain" | "great britain" | "england" | "scotland" | "wales" => "gb",
        "uae" | "emirates" => "ae",
        "holland" => "nl",
        "korea" => "kr",
        "czechia" | "czech republic" => "cz",
        _ => return None,
    })
}

/// Cities named `text`, biggest first. Remembered, since backspacing and retyping asks for
/// the same text again and the answer doesn't change.
async fn search(text: &str) -> Result<Vec<Found>, String> {
    #[derive(Deserialize)]
    struct Reply {
        #[serde(default)]
        results: Vec<City>,
    }
    #[derive(Deserialize)]
    struct City {
        name: String,
        #[serde(default)]
        admin1: String,
        #[serde(default)]
        country: String,
        #[serde(default)]
        country_code: String,
        latitude: f64,
        longitude: f64,
        #[serde(default)]
        population: u64,
    }
    static SEEN: Mutex<Vec<(String, Vec<Found>)>> = Mutex::new(Vec::new());
    let key = text.to_lowercase();
    if let Some((_, found)) = SEEN
        .lock()
        .ok()
        .and_then(|seen| seen.iter().find(|(seen, _)| *seen == key).cloned())
    {
        return Ok(found);
    }
    let found: Reply = client()
        .get(format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={}&count=30&language=en",
            urlencoding::encode(text)
        ))
        .timeout(TIMEOUT)
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    // The geocoder puts exact names first, so a few villages called "Billi" beat Billings;
    // the biggest places are the likely ones.
    let mut results = found.results;
    results.sort_by_key(|city| std::cmp::Reverse(city.population));
    let found = results
        .into_iter()
        .map(|city| Found {
            place: Place {
                name: city.name,
                region: city.admin1,
                country: city.country,
                latitude: city.latitude,
                longitude: city.longitude,
            },
            country_code: city.country_code,
        })
        .collect::<Vec<_>>();
    if let Ok(mut seen) = SEEN.lock() {
        if seen.len() >= 64 {
            seen.remove(0);
        }
        seen.push((key, found.clone()));
    }
    Ok(found)
}

/// The forecast for a city typed in the bar ("weather tokyo"), kept for 30 minutes.
pub async fn forecast_at(text: &str) -> Result<Option<Forecast>, String> {
    static TYPED: Mutex<Vec<(String, Forecast)>> = Mutex::new(Vec::new());
    let key = text.trim().to_lowercase();
    if key.is_empty() {
        return Ok(None);
    }
    if let Ok(typed) = TYPED.lock()
        && let Some((_, forecast)) = typed.iter().find(|(name, forecast)| {
            *name == key && now_ms().saturating_sub(forecast.fetched_at) < REFRESH_MS
        })
    {
        return Ok(Some(forecast.clone()));
    }
    let Some(place) = place_for(&key).await? else {
        return Ok(None);
    };
    let found = forecast(client(), place).await?;
    if let Ok(mut typed) = TYPED.lock() {
        typed.retain(|(name, _)| *name != key);
        typed.push((key, found.clone()));
        if typed.len() > 8 {
            typed.remove(0);
        }
    }
    Ok(Some(found))
}

/// Open-Meteo's reply: each series is a column, and any value can be missing.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Raw {
    utc_offset_seconds: i64,
    current: RawCurrent,
    hourly: RawHourly,
    daily: RawDaily,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawCurrent {
    temperature_2m: Option<f64>,
    apparent_temperature: Option<f64>,
    weather_code: Option<f64>,
    wind_speed_10m: Option<f64>,
    is_day: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawHourly {
    time: Vec<i64>,
    temperature_2m: Vec<Option<f64>>,
    weather_code: Vec<Option<f64>>,
    precipitation_probability: Vec<Option<f64>>,
    is_day: Vec<Option<f64>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawDaily {
    time: Vec<i64>,
    weather_code: Vec<Option<f64>>,
    temperature_2m_max: Vec<Option<f64>>,
    temperature_2m_min: Vec<Option<f64>>,
    precipitation_probability_max: Vec<Option<f64>>,
    uv_index_max: Vec<Option<f64>>,
}

fn at(column: &[Option<f64>], index: usize) -> f64 {
    column.get(index).copied().flatten().unwrap_or(0.0)
}

fn code(value: f64) -> u8 {
    value.clamp(0.0, 99.0) as u8
}

fn percent(value: f64) -> u8 {
    value.clamp(0.0, 100.0).round() as u8
}

impl Raw {
    fn into_forecast(self, place: Place, now: u64) -> Forecast {
        let current = Current {
            temperature: self.current.temperature_2m.unwrap_or(0.0),
            feels_like: self.current.apparent_temperature.unwrap_or(0.0),
            code: code(self.current.weather_code.unwrap_or(0.0)),
            wind: self.current.wind_speed_10m.unwrap_or(0.0),
            is_day: self.current.is_day.unwrap_or(1.0) > 0.0,
        };
        let hours = &self.hourly;
        let hourly = (0..hours.time.len())
            .map(|index| Hour {
                time: hours.time[index],
                temperature: at(&hours.temperature_2m, index),
                code: code(at(&hours.weather_code, index)),
                precipitation: percent(at(&hours.precipitation_probability, index)),
                is_day: at(&hours.is_day, index) > 0.0,
            })
            .collect();
        let days = &self.daily;
        let daily = (0..days.time.len())
            .map(|index| Day {
                time: days.time[index],
                code: code(at(&days.weather_code, index)),
                high: at(&days.temperature_2m_max, index),
                low: at(&days.temperature_2m_min, index),
                precipitation: percent(at(&days.precipitation_probability_max, index)),
                uv: at(&days.uv_index_max, index),
            })
            .collect();
        Forecast {
            place,
            fetched_at: now,
            utc_offset_seconds: self.utc_offset_seconds,
            current,
            hourly,
            daily,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn city(region: &str, country: &str, code: &str) -> Found {
        Found {
            place: Place {
                region: region.into(),
                country: country.into(),
                ..Place::default()
            },
            country_code: code.into(),
        }
    }

    #[test]
    fn a_place_is_in_its_region_or_country_by_name_code_or_everyday_name() {
        let raleigh = city("North Carolina", "United States", "US");
        for qualifier in [
            "nc",
            "NC",
            "n.c.",
            "north carolina",
            "us",
            "usa",
            "united states",
        ] {
            assert!(is_in(&raleigh, qualifier), "{qualifier}");
        }
        assert!(!is_in(&raleigh, "sc"));
        assert!(!is_in(&raleigh, "ca"));

        let stockholm = city("Stockholm County", "Sweden", "SE");
        assert!(is_in(&stockholm, "sweden"));
        assert!(is_in(&stockholm, "se"));
        assert!(is_in(&city("England", "United Kingdom", "GB"), "uk"));
        // Abbreviations belong to one country: "on" is Ontario, not anywhere in the US.
        assert!(is_in(&city("Ontario", "Canada", "CA"), "on"));
        assert!(!is_in(&city("Oregon", "United States", "US"), "on"));
    }

    #[test]
    fn reads_open_meteo_columns_and_tolerates_gaps() {
        let raw: Raw = serde_json::from_str(
            r#"{
                "utc_offset_seconds": -25200,
                "current": {"temperature_2m": 14.2, "apparent_temperature": 12.9,
                            "weather_code": 3, "wind_speed_10m": 11.5, "is_day": 0},
                "hourly": {"time": [1761534000, 1761537600],
                           "temperature_2m": [14.0, null],
                           "weather_code": [3, 61],
                           "precipitation_probability": [10, 70],
                           "is_day": [0, 1]},
                "daily": {"time": [1761462000],
                          "weather_code": [61],
                          "temperature_2m_max": [16.1],
                          "temperature_2m_min": [8.3],
                          "precipitation_probability_max": [80],
                          "uv_index_max": [2.4]}
            }"#,
        )
        .unwrap();
        let forecast = raw.into_forecast(Place::default(), 5);
        assert_eq!(forecast.utc_offset_seconds, -25200);
        assert_eq!(forecast.current.code, 3);
        assert!(!forecast.current.is_day);
        assert_eq!(forecast.hourly.len(), 2);
        assert_eq!(forecast.hourly[1].temperature, 0.0);
        assert_eq!(forecast.hourly[1].precipitation, 70);
        assert_eq!(forecast.daily[0].code, 61);
        assert_eq!(forecast.daily[0].high, 16.1);
    }

    fn named(name: &str) -> Place {
        Place {
            name: name.into(),
            ..Place::default()
        }
    }

    #[test]
    fn reads_geojs_text_coordinates_and_wants_a_city() {
        let read = |json: &str| serde_json::from_str::<GeoJs>(json).unwrap().into_place();
        let place = read(
            r#"{"city": "Portland", "region": "Oregon", "country": "United States",
                "latitude": "45.52", "longitude": "-122.68", "accuracy": 20}"#,
        )
        .unwrap();
        assert_eq!(place.name, "Portland");
        assert_eq!((place.latitude, place.longitude), (45.52, -122.68));
        assert!(
            read(r#"{"country": "United States", "latitude": "37.751", "longitude": "-97.822"}"#)
                .is_none()
        );
        assert!(read(r#"{"city": "Portland", "latitude": "nil", "longitude": "nil"}"#).is_none());
    }

    fn fetched(place: Option<&str>, lookup: Lookup, works: bool) -> Fetched {
        let place = place.map(named);
        Fetched {
            forecast: if works {
                Ok(Forecast {
                    place: place.clone().unwrap(),
                    ..Forecast::default()
                })
            } else {
                Err("offline".into())
            },
            place,
            lookup,
        }
    }

    fn showing(city: &str) -> Cache {
        Cache {
            forecast: Some(Forecast {
                place: named(city),
                ..Forecast::default()
            }),
            ..Cache::default()
        }
    }

    #[test]
    fn a_failed_lookup_uses_the_last_place_known_and_says_it_failed() {
        let (old, new) = (named("Portland"), named("Seattle"));
        assert_eq!(
            located(Ok(new.clone()), Some(&old)),
            (Ok(new), Lookup::Found)
        );
        assert_eq!(
            located(Err("429".into()), Some(&old)),
            (Ok(old.clone()), Lookup::Failed)
        );
        assert_eq!(
            located(Err("429".into()), None),
            (Err("429".into()), Lookup::Failed)
        );
    }

    #[test]
    fn a_found_place_is_kept_even_when_its_forecast_fails() {
        let mut cache = Cache::default();
        assert!(cache.keep_place(&fetched(Some("Seattle"), Lookup::Found, false), 7));
        assert_eq!(
            (cache.ip_place, cache.ip_place_at),
            (Some(named("Seattle")), 7)
        );

        // A picked city, or the last place known, isn't a new answer from the lookup.
        for lookup in [Lookup::NotAsked, Lookup::Failed] {
            let mut cache = Cache::default();
            assert!(!cache.keep_place(&fetched(Some("Tokyo"), lookup, true), 7));
            assert!(cache.ip_place.is_none());
        }
    }

    #[test]
    fn a_failed_forecast_keeps_the_last_one_only_for_the_same_city() {
        for place in [None, Some("Portland")] {
            let mut cache = showing("Tokyo");
            assert!(cache.keep_forecast(fetched(place, Lookup::NotAsked, false)));
            assert!(cache.forecast.is_none());
        }

        let mut cache = showing("Tokyo");
        let mut nearby = fetched(Some("Tokyo"), Lookup::Found, false);
        nearby.place.as_mut().unwrap().latitude = 0.01;
        assert!(!cache.keep_forecast(nearby));
        assert!(cache.forecast.is_some());

        assert!(cache.keep_forecast(fetched(Some("Portland"), Lookup::NotAsked, true)));
        assert_eq!(cache.forecast.unwrap().place, named("Portland"));
    }

    /// Finds this computer by IP and gets its weather, for real.
    /// `cargo test -- --ignored here_live --nocapture`
    #[test]
    #[ignore]
    fn here_live() {
        let client = reqwest::Client::new();
        let found = tauri::async_runtime::block_on(async {
            let place = ip_place(&client).await?;
            forecast(&client, place).await
        })
        .unwrap();
        println!("{:?} {:?}", found.place, found.current);
        assert!(!found.hourly.is_empty());
    }

    /// Asks Open-Meteo for real. `cargo test -- --ignored weather_live --nocapture`
    #[test]
    #[ignore]
    fn weather_live() {
        let found = tauri::async_runtime::block_on(forecast_at("Portland")).unwrap();
        println!("{found:#?}");
        assert!(found.is_some());
    }
}

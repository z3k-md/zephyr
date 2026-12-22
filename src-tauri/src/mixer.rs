//! Channels: the fixed, numbered slots the Sound view, the volume keys and the overlay move,
//! the way a hardware mixer's knob n is always channel n. Master is the output device; every
//! other channel is a set of programs, and one catch-all, Other, takes whatever no channel
//! names. A channel's level is its loudest app's, and setting it sets all of them alike.
//!
//! Every way of moving a level is a [`Command`] on a channel's key, so a future control
//! surface (a serial knob box, say) is one more caller of [`run`]: `Set` for an absolute knob,
//! `Step` for keys, wheels and encoders.

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use crate::audio::Level;
use crate::audio::{self, Device, SYSTEM_KEY, Sound, Target};

pub const MASTER_KEY: &str = "master";
pub const REST_KEY: &str = "rest";
/// One per digit key.
pub const MAX_CHANNELS: usize = 9;

/// A channel as saved (Persisted::channels), in the order the digits and knobs take them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    /// `master`, `rest`, or one made from the name it was given.
    pub key: String,
    pub name: String,
    /// The programs it holds, by file name in lowercase (`discord.exe`), or `system` for
    /// system sounds. A file name, not a path, so an app that updates into a new folder
    /// stays put. Empty for master and rest.
    #[serde(default)]
    pub apps: Vec<String>,
}

impl Channel {
    fn new(key: &str, name: &str, apps: &[&str]) -> Channel {
        Channel {
            key: key.to_string(),
            name: name.to_string(),
            apps: apps.iter().map(|app| app.to_string()).collect(),
        }
    }
}

/// What a new install starts with: Maestro's four knobs.
pub fn defaults() -> Vec<Channel> {
    vec![
        Channel::new(MASTER_KEY, "Master", &[]),
        Channel::new("chrome", "Chrome", &["chrome.exe"]),
        Channel::new("discord", "Discord", &["discord.exe"]),
        Channel::new(REST_KEY, "Other", &[]),
    ]
}

/// The saved channels made sound: exactly one master and one rest (added at the ends if
/// missing), no app in two channels, no repeated key, and no more than [`MAX_CHANNELS`].
pub fn normalize(saved: &[Channel]) -> Vec<Channel> {
    let mut list: Vec<Channel> = Vec::new();
    let mut seen_apps: Vec<String> = Vec::new();
    for channel in saved {
        if list.iter().any(|kept| kept.key == channel.key) || channel.key.is_empty() {
            continue;
        }
        let mut channel = channel.clone();
        if channel.key == MASTER_KEY || channel.key == REST_KEY {
            channel.apps.clear();
        }
        channel.apps.retain(|app| {
            let app = app.to_lowercase();
            let fresh = !seen_apps.contains(&app);
            seen_apps.push(app);
            fresh
        });
        for app in &mut channel.apps {
            *app = app.to_lowercase();
        }
        list.push(channel);
    }
    if !list.iter().any(|channel| channel.key == MASTER_KEY) {
        list.insert(0, Channel::new(MASTER_KEY, "Master", &[]));
    }
    if !list.iter().any(|channel| channel.key == REST_KEY) {
        list.push(Channel::new(REST_KEY, "Other", &[]));
    }
    while list.len() > MAX_CHANNELS {
        let Some(at) = list
            .iter()
            .rposition(|channel| channel.key != MASTER_KEY && channel.key != REST_KEY)
        else {
            break;
        };
        list.remove(at);
    }
    list
}

/// The name an app goes by in a channel: its program's file name, or `system`.
pub fn app_id(key: &str) -> String {
    key.rsplit(['\\', '/']).next().unwrap_or(key).to_lowercase()
}

/// Which channel an app plays through: the one naming it, or rest.
fn channel_of<'a>(channels: &'a [Channel], key: &str) -> &'a str {
    let id = app_id(key);
    channels
        .iter()
        .find(|channel| channel.apps.contains(&id))
        .map_or(REST_KEY, |channel| channel.key.as_str())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Master,
    Apps,
    Rest,
}

/// A channel as it is now.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelLevel {
    pub key: String,
    pub name: String,
    pub icon: String,
    pub kind: Kind,
    /// 0–1: master's level, or the loudest of its apps'.
    pub volume: f32,
    /// Master muted, or every one of its apps.
    pub muted: bool,
    /// 0–1, how loud it is right now.
    pub peak: f32,
    /// One of its apps is playing (master always is).
    pub active: bool,
    /// Has an app open to move: false leaves it idle, with nothing for its level to change.
    pub open: bool,
}

/// An app open on the default device, and the channel it plays through.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MixerApp {
    pub key: String,
    pub name: String,
    pub icon: String,
    pub volume: f32,
    pub muted: bool,
    pub peak: f32,
    pub active: bool,
    pub channel: String,
}

/// The Sound view's refresh: devices, the channels in order, and every app with its channel.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mixer {
    pub device: Option<Device>,
    pub devices: Vec<Device>,
    pub channels: Vec<ChannelLevel>,
    pub apps: Vec<MixerApp>,
}

impl Mixer {
    /// The channels as the volume overlay and the bar's drawer show them.
    #[cfg(windows)]
    pub fn levels(&self) -> Vec<Level> {
        self.channels
            .iter()
            .map(|channel| Level {
                key: channel.key.clone(),
                name: channel.name.clone(),
                icon: channel.icon.clone(),
                volume: channel.volume,
                muted: channel.muted,
                active: channel.active,
            })
            .collect()
    }
}

/// Sorts what the system reports into `channels` (already [`normalize`]d).
fn assemble(sound: Sound, channels: &[Channel]) -> Mixer {
    let mut apps: Vec<MixerApp> = sound
        .apps
        .into_iter()
        .map(|app| MixerApp {
            channel: channel_of(channels, &app.key).to_string(),
            key: app.key,
            name: app.name,
            icon: app.icon,
            volume: app.volume,
            muted: app.muted,
            peak: app.peak,
            active: app.active,
        })
        .collect();
    let order = |key: &str| channels.iter().position(|channel| channel.key == key);
    apps.sort_by(|a, b| {
        order(&a.channel)
            .cmp(&order(&b.channel))
            .then((a.key == SYSTEM_KEY).cmp(&(b.key == SYSTEM_KEY)))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let levels = channels
        .iter()
        .map(|channel| {
            if channel.key == MASTER_KEY {
                return ChannelLevel {
                    key: channel.key.clone(),
                    name: channel.name.clone(),
                    icon: "glyph:speaker".to_string(),
                    kind: Kind::Master,
                    volume: sound.volume,
                    muted: sound.muted,
                    peak: sound.peak,
                    active: true,
                    open: true,
                };
            }
            let members: Vec<&MixerApp> = apps
                .iter()
                .filter(|app| app.channel == channel.key)
                .collect();
            let rest = channel.key == REST_KEY;
            ChannelLevel {
                key: channel.key.clone(),
                name: channel.name.clone(),
                // Its first app's icon; with none open, the name's monogram.
                icon: if rest {
                    "glyph:grid".to_string()
                } else {
                    members
                        .first()
                        .map(|app| app.icon.clone())
                        .unwrap_or_default()
                },
                kind: if rest { Kind::Rest } else { Kind::Apps },
                volume: members.iter().map(|app| app.volume).fold(0.0, f32::max),
                muted: !members.is_empty() && members.iter().all(|app| app.muted),
                peak: members.iter().map(|app| app.peak).fold(0.0, f32::max),
                active: members.iter().any(|app| app.active),
                open: !members.is_empty(),
            }
        })
        .collect();
    Mixer {
        device: sound.device,
        devices: sound.devices,
        channels: levels,
        apps,
    }
}

/// Every channel and app now, sorted by the saved channels.
pub fn snapshot(saved: &[Channel]) -> Option<Mixer> {
    Some(assemble(audio::snapshot()?, &normalize(saved)))
}

/// A change to one channel's level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    /// To a level, 0–1: a slider, or an absolute knob.
    Set(f32),
    /// By a step, -1–1, snapped to whole percents; going up unmutes. Keys, the wheel, encoders.
    #[cfg_attr(not(windows), allow(dead_code))]
    Step(f32),
    Mute(bool),
    /// The volume keys' mute, which only Windows takes over.
    #[cfg_attr(not(windows), allow(dead_code))]
    ToggleMute,
}

impl Command {
    /// The level and mute after this command, from the ones before it.
    fn apply(self, level: f32, muted: bool) -> (f32, bool) {
        match self {
            Command::Set(level) => (level.clamp(0.0, 1.0), muted),
            Command::Step(delta) => {
                let next = ((level + delta) * 100.0).round() / 100.0;
                (next.clamp(0.0, 1.0), muted && delta <= 0.0)
            }
            Command::Mute(mute) => (level, mute),
            Command::ToggleMute => (level, !muted),
        }
    }
}

/// Runs `command` on the channel `key` and returns the mix after it, or None when the channel
/// is unknown or has nothing open to change.
pub fn run(saved: &[Channel], key: &str, command: Command) -> Option<Mixer> {
    let channels = normalize(saved);
    let mut mixer = assemble(audio::snapshot()?, &channels);
    let target = target(&mixer, key)?;
    let after = audio::change(&target, |level, muted| {
        let (level, mute) = command.apply(level, muted);
        (level, Some(mute))
    })?;
    settle(&mut mixer, key, after);
    Some(mixer)
}

/// What the channel `key` moves: the device for master, else every app in it. None when it
/// has nothing open.
fn target(mixer: &Mixer, key: &str) -> Option<Target> {
    if key == MASTER_KEY {
        return Some(Target::Master);
    }
    let keys: Vec<String> = mixer
        .apps
        .iter()
        .filter(|app| app.channel == key)
        .map(|app| app.key.clone())
        .collect();
    (!keys.is_empty()).then_some(Target::Apps(keys))
}

/// Writes the level the system settled on back to the channel `key` and its apps, so the mix
/// returned matches without another snapshot.
fn settle(mixer: &mut Mixer, key: &str, (volume, muted): (f32, bool)) {
    for app in mixer.apps.iter_mut().filter(|app| app.channel == key) {
        app.volume = volume;
        app.muted = muted;
    }
    if let Some(channel) = mixer.channels.iter_mut().find(|channel| channel.key == key) {
        channel.volume = volume;
        channel.muted = muted;
    }
}

/// Puts the app `key` in channel `to`; rest takes it out of every channel.
pub fn assign(saved: &mut Vec<Channel>, key: &str, to: &str) -> Result<(), String> {
    let mut channels = normalize(saved);
    if to == MASTER_KEY {
        return Err("Master is the output device; apps go in the other channels".into());
    }
    if !channels.iter().any(|channel| channel.key == to) {
        return Err(format!("No channel {to}"));
    }
    let id = app_id(key);
    for channel in &mut channels {
        channel.apps.retain(|app| app != &id);
        if channel.key == to && to != REST_KEY {
            channel.apps.push(id.clone());
        }
    }
    *saved = channels;
    Ok(())
}

/// A new channel, just before Other, holding the app `key` and named `name`. Returns its key.
pub fn add(saved: &mut Vec<Channel>, key: &str, name: &str) -> Result<String, String> {
    let mut channels = normalize(saved);
    if channels.len() >= MAX_CHANNELS {
        return Err(format!("{MAX_CHANNELS} channels is the most there can be"));
    }
    let id = app_id(key);
    for channel in &mut channels {
        channel.apps.retain(|app| app != &id);
    }
    let base: String = name
        .to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let base = if base.is_empty() || base == MASTER_KEY || base == REST_KEY {
        "channel".to_string()
    } else {
        base
    };
    let mut channel_key = base.clone();
    let mut count = 2;
    while channels.iter().any(|channel| channel.key == channel_key) {
        channel_key = format!("{base}{count}");
        count += 1;
    }
    let at = channels
        .iter()
        .position(|channel| channel.key == REST_KEY)
        .unwrap_or(channels.len());
    channels.insert(
        at,
        Channel {
            key: channel_key.clone(),
            name: name.trim().to_string(),
            apps: vec![id],
        },
    );
    *saved = channels;
    Ok(channel_key)
}

/// Takes away channel `key`; its apps fall to Other. Master and Other always stay.
pub fn remove(saved: &mut Vec<Channel>, key: &str) -> Result<(), String> {
    if key == MASTER_KEY || key == REST_KEY {
        return Err("Master and Other always stay".into());
    }
    let mut channels = normalize(saved);
    let before = channels.len();
    channels.retain(|channel| channel.key != key);
    if channels.len() == before {
        return Err(format!("No channel {key}"));
    }
    *saved = channels;
    Ok(())
}

/// Moves channel `key` one place left (`by` < 0) or right, so it takes another digit (and
/// knob).
pub fn shift(saved: &mut Vec<Channel>, key: &str, by: i32) -> Result<(), String> {
    let mut channels = normalize(saved);
    let at = channels
        .iter()
        .position(|channel| channel.key == key)
        .ok_or_else(|| format!("No channel {key}"))?;
    let to = at as i64 + i64::from(by.signum());
    if to < 0 || to >= channels.len() as i64 {
        return Ok(());
    }
    channels.swap(at, to as usize);
    *saved = channels;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::AppAudio;

    fn app(path: &str, name: &str, volume: f32, muted: bool) -> AppAudio {
        AppAudio {
            key: path.to_lowercase(),
            name: name.to_string(),
            icon: format!("app:exe:{path}"),
            volume,
            muted,
            peak: 0.0,
            active: true,
        }
    }

    fn sound(apps: Vec<AppAudio>) -> Sound {
        Sound {
            device: None,
            devices: Vec::new(),
            volume: 0.5,
            muted: false,
            peak: 0.0,
            apps,
        }
    }

    fn keys(channels: &[Channel]) -> Vec<&str> {
        channels
            .iter()
            .map(|channel| channel.key.as_str())
            .collect()
    }

    #[test]
    fn defaults_are_maestros_four_knobs() {
        assert_eq!(keys(&defaults()), ["master", "chrome", "discord", "rest"]);
        assert_eq!(normalize(&defaults()), defaults());
    }

    #[test]
    fn normalize_restores_master_and_rest_and_drops_repeats() {
        let saved = vec![
            Channel::new("chrome", "Chrome", &["Chrome.exe"]),
            Channel::new("chrome", "Again", &[]),
            Channel::new("web", "Web", &["chrome.exe", "firefox.exe"]),
        ];
        let channels = normalize(&saved);
        assert_eq!(keys(&channels), ["master", "chrome", "web", "rest"]);
        assert_eq!(channels[1].apps, ["chrome.exe"]);
        assert_eq!(channels[2].apps, ["firefox.exe"]);
    }

    #[test]
    fn normalize_caps_the_count_but_keeps_master_and_rest() {
        let mut saved = defaults();
        for index in 0..12 {
            saved.push(Channel::new(&format!("c{index}"), "C", &[]));
        }
        let channels = normalize(&saved);
        assert_eq!(channels.len(), MAX_CHANNELS);
        assert!(channels.iter().any(|channel| channel.key == REST_KEY));
        assert_eq!(channels[0].key, MASTER_KEY);
    }

    #[test]
    fn app_id_is_the_file_name() {
        assert_eq!(
            app_id(r"c:\users\z\appdata\local\discord\app-1.0.9\discord.exe"),
            "discord.exe"
        );
        assert_eq!(app_id("system"), "system");
    }

    #[test]
    fn apps_sort_into_their_channels_and_the_rest_into_other() {
        let mixer = assemble(
            sound(vec![
                app(r"C:\Apps\Spotify.exe", "Spotify", 0.3, false),
                app(r"C:\Chrome\chrome.exe", "Chrome", 0.8, false),
                app(r"C:\Discord\app-1\Discord.exe", "Discord", 0.6, true),
            ]),
            &defaults(),
        );
        let channel = |key: &str| {
            mixer
                .channels
                .iter()
                .find(|channel| channel.key == key)
                .unwrap()
        };
        assert_eq!(channel("master").volume, 0.5);
        assert_eq!(channel("chrome").volume, 0.8);
        assert!(channel("discord").muted);
        assert_eq!(channel("rest").volume, 0.3);
        assert_eq!(channel("rest").kind, Kind::Rest);
        let order: Vec<&str> = mixer.apps.iter().map(|app| app.channel.as_str()).collect();
        assert_eq!(order, ["chrome", "discord", "rest"]);
    }

    #[test]
    fn a_channel_with_nothing_open_is_idle() {
        let mixer = assemble(sound(Vec::new()), &defaults());
        let chrome = &mixer.channels[1];
        assert!(!chrome.open);
        assert!(!chrome.muted);
        assert_eq!(chrome.icon, "");
    }

    #[test]
    fn a_channel_reads_as_its_loudest_app() {
        let mut saved = defaults();
        add(&mut saved, r"c:\a\game.exe", "Games").unwrap();
        assign(&mut saved, r"c:\b\other-game.exe", "games").unwrap();
        let mixer = assemble(
            sound(vec![
                app(r"C:\a\game.exe", "Game", 0.2, false),
                app(r"C:\b\other-game.exe", "Other game", 0.7, true),
            ]),
            &saved,
        );
        let games = mixer
            .channels
            .iter()
            .find(|channel| channel.key == "games")
            .unwrap();
        assert_eq!(games.volume, 0.7);
        assert!(!games.muted, "muted only when every app is");
    }

    #[test]
    fn commands_move_the_level() {
        assert_eq!(Command::Set(1.4).apply(0.2, true), (1.0, true));
        assert_eq!(Command::Step(0.02).apply(0.5, true), (0.52, false));
        assert_eq!(Command::Step(-0.02).apply(0.01, true), (0.0, true));
        assert_eq!(Command::ToggleMute.apply(0.3, false), (0.3, true));
        assert_eq!(Command::Mute(false).apply(0.3, true), (0.3, false));
    }

    fn two_chromes() -> Mixer {
        assemble(
            sound(vec![
                app(r"C:\Chrome\chrome.exe", "Chrome", 0.8, false),
                app(r"C:\Beta\Chrome.exe", "Chrome Beta", 0.4, true),
                app(r"C:\Apps\Spotify.exe", "Spotify", 0.3, false),
            ]),
            &defaults(),
        )
    }

    #[test]
    fn a_channel_targets_the_device_or_its_apps() {
        let mixer = two_chromes();
        assert_eq!(target(&mixer, MASTER_KEY), Some(Target::Master));
        assert_eq!(
            target(&mixer, "chrome"),
            Some(Target::Apps(vec![
                r"c:\chrome\chrome.exe".to_string(),
                r"c:\beta\chrome.exe".to_string(),
            ]))
        );
        assert_eq!(target(&mixer, "discord"), None, "nothing open");
        assert_eq!(target(&mixer, "gone"), None, "unknown channel");
    }

    #[test]
    fn settling_a_channel_moves_every_member_and_its_row() {
        let mut mixer = two_chromes();
        settle(&mut mixer, "chrome", (0.6, false));
        let chrome: Vec<(f32, bool)> = mixer
            .apps
            .iter()
            .filter(|app| app.channel == "chrome")
            .map(|app| (app.volume, app.muted))
            .collect();
        assert_eq!(chrome, [(0.6, false), (0.6, false)]);
        let row = &mixer.channels[1];
        assert_eq!(
            (row.key.as_str(), row.volume, row.muted),
            ("chrome", 0.6, false)
        );
        let spotify = mixer
            .apps
            .iter()
            .find(|app| app.channel == REST_KEY)
            .unwrap();
        assert_eq!(
            (spotify.volume, spotify.muted),
            (0.3, false),
            "other channels stay"
        );
    }

    #[test]
    fn assign_moves_an_app_between_channels() {
        let mut saved = defaults();
        assign(&mut saved, r"c:\x\chrome.exe", "discord").unwrap();
        assert!(saved[1].apps.is_empty());
        assert_eq!(saved[2].apps, ["discord.exe", "chrome.exe"]);
        assign(&mut saved, r"c:\x\chrome.exe", REST_KEY).unwrap();
        assert_eq!(saved[2].apps, ["discord.exe"]);
        assert!(assign(&mut saved, r"c:\x\chrome.exe", MASTER_KEY).is_err());
        assert!(assign(&mut saved, r"c:\x\chrome.exe", "nope").is_err());
    }

    #[test]
    fn add_puts_a_channel_before_other_with_a_fresh_key() {
        let mut saved = defaults();
        let key = add(&mut saved, r"c:\x\discord.exe", "Chrome").unwrap();
        assert_eq!(key, "chrome2");
        assert_eq!(
            keys(&saved),
            ["master", "chrome", "discord", "chrome2", "rest"]
        );
        assert!(saved[2].apps.is_empty(), "the app left its old channel");
        while saved.len() < MAX_CHANNELS {
            add(&mut saved, "c:\\x\\y.exe", "Y").unwrap();
        }
        assert!(add(&mut saved, "c:\\x\\z.exe", "Z").is_err());
    }

    /// Prints this computer's channels: `cargo test prints_the_channels -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn prints_the_channels() {
        println!("{:#?}", snapshot(&defaults()));
    }

    #[test]
    fn remove_and_shift() {
        let mut saved = defaults();
        assert!(remove(&mut saved, MASTER_KEY).is_err());
        remove(&mut saved, "chrome").unwrap();
        assert_eq!(keys(&saved), ["master", "discord", "rest"]);
        shift(&mut saved, "discord", -1).unwrap();
        assert_eq!(keys(&saved), ["discord", "master", "rest"]);
        shift(&mut saved, "discord", -1).unwrap();
        assert_eq!(keys(&saved), ["discord", "master", "rest"]);
    }
}

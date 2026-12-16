use tauri::{AppHandle, Manager};

use super::{blocking, save};
use crate::audio;
use crate::mixer::{self, Command, Mixer};
use crate::state::{AppState, Persisted};
use crate::volume_keys;

/// The saved channels, for a command on a blocking thread.
fn channels(app: &AppHandle) -> Result<Vec<mixer::Channel>, String> {
    Ok(app.state::<AppState>().snapshot()?.channels.clone())
}

/// Runs `command` on channel `key` (`master`, `rest` or one of the user's).
async fn run(app: AppHandle, key: String, command: Command) -> Result<(), String> {
    blocking(move || {
        mixer::run(&channels(&app)?, &key, command);
        Ok(())
    })
    .await
}

/// The Sound view's refresh: devices, the channels and every app, with how loud each is now.
#[tauri::command]
pub async fn sound_snapshot(app: AppHandle) -> Result<Option<Mixer>, String> {
    blocking(move || Ok(mixer::snapshot(&channels(&app)?))).await
}

/// Sets a channel's level, 0–1.
#[tauri::command]
pub async fn sound_set_volume(app: AppHandle, key: String, volume: f32) -> Result<(), String> {
    run(app, key, Command::Set(volume.clamp(0.0, 1.0))).await
}

/// Moves a channel by `delta`, -1–1.
#[tauri::command]
pub async fn sound_step(app: AppHandle, key: String, delta: f32) -> Result<(), String> {
    run(app, key, Command::Step(delta.clamp(-1.0, 1.0))).await
}

#[tauri::command]
pub async fn sound_set_muted(app: AppHandle, key: String, muted: bool) -> Result<(), String> {
    run(app, key, Command::Mute(muted)).await
}

/// Puts the app `app_key` in channel `channel` (`rest` takes it out of every channel).
#[tauri::command]
pub async fn sound_assign(
    app: AppHandle,
    app_key: String,
    channel: String,
) -> Result<Persisted, String> {
    save(app, move |persisted| {
        mixer::assign(&mut persisted.channels, &app_key, &channel)
    })
    .await
}

/// A new channel holding the app `app_key`, named `name`, just before Other.
#[tauri::command]
pub async fn sound_add_channel(
    app: AppHandle,
    app_key: String,
    name: String,
) -> Result<Persisted, String> {
    save(app, move |persisted| {
        mixer::add(&mut persisted.channels, &app_key, &name).map(|_| ())
    })
    .await
}

/// Takes away a channel; its apps fall to Other.
#[tauri::command]
pub async fn sound_remove_channel(app: AppHandle, channel: String) -> Result<Persisted, String> {
    save(app, move |persisted| {
        mixer::remove(&mut persisted.channels, &channel)
    })
    .await
}

/// Moves a channel one place left (`by` < 0) or right.
#[tauri::command]
pub async fn sound_shift_channel(
    app: AppHandle,
    channel: String,
    by: i32,
) -> Result<Persisted, String> {
    save(app, move |persisted| {
        mixer::shift(&mut persisted.channels, &channel, by)
    })
    .await
}

/// Makes a device the default output.
#[tauri::command]
pub async fn sound_set_device(id: String) -> Result<(), String> {
    blocking(move || audio::set_default_device(&id)).await
}

/// Settings › Sound: whether Zephyr takes the volume keys and shows its own overlay.
#[tauri::command]
pub async fn save_volume_keys(app: AppHandle, on: bool) -> Result<Persisted, String> {
    let snapshot = save(app.clone(), move |persisted| {
        persisted.volume_keys = on;
        Ok(())
    })
    .await?;
    volume_keys::apply(&app, &snapshot);
    Ok(snapshot)
}

/// Settings › Sound: where the overlay shows, `bottom`, `top` or `bottom-right`.
#[tauri::command]
pub async fn save_volume_overlay(app: AppHandle, position: String) -> Result<Persisted, String> {
    if !volume_keys::POSITIONS.contains(&position.as_str()) {
        return Err(format!("Unknown overlay position {position}"));
    }
    let snapshot = save(app.clone(), move |persisted| {
        persisted.volume_overlay = position;
        Ok(())
    })
    .await?;
    volume_keys::apply(&app, &snapshot);
    Ok(snapshot)
}

/// The wheel over the volume overlay: the target a notch louder or quieter.
#[tauri::command]
pub fn osd_wheel(delta: f32) {
    volume_keys::wheel(delta.clamp(-0.2, 0.2));
}

/// A click on the volume overlay opens the Sound view on the overlay's target.
#[tauri::command]
pub fn osd_open_sound(app: AppHandle, key: Option<String>) {
    volume_keys::open_sound(&app, key);
}

/// The pointer came onto the volume overlay (true) or left it.
#[tauri::command]
pub fn osd_hold(app: AppHandle, on: bool) {
    volume_keys::hold(&app, on);
}

/// A volume key pressed with the bar in front, where the hook doesn't see it.
#[tauri::command]
pub fn volume_key(key: String, alt: bool) {
    volume_keys::press(&key, alt);
}

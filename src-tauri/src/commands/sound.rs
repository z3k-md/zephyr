use tauri::AppHandle;

use super::{blocking, save};
use crate::audio::{self, Level, Sound, Target};
use crate::state::Persisted;
use crate::volume_keys;

/// The Sound view's refresh: devices, master and every app, with how loud each is now.
#[tauri::command]
pub async fn sound_snapshot() -> Result<Option<Sound>, String> {
    blocking(|| Ok(audio::snapshot())).await
}

/// Sets master (`key` = `master`) or an app's level, 0–1.
#[tauri::command]
pub async fn sound_set_volume(key: String, volume: f32) -> Result<Option<Level>, String> {
    blocking(move || {
        Ok(audio::set_volume(
            &Target::from_key(&key),
            volume.clamp(0.0, 1.0),
        ))
    })
    .await
}

/// Moves master or an app by `delta`, -1–1.
#[tauri::command]
pub async fn sound_step(key: String, delta: f32) -> Result<Option<Level>, String> {
    blocking(move || Ok(audio::step(&Target::from_key(&key), delta.clamp(-1.0, 1.0)))).await
}

#[tauri::command]
pub async fn sound_set_muted(key: String, muted: bool) -> Result<Option<Level>, String> {
    blocking(move || Ok(audio::set_muted(&Target::from_key(&key), muted))).await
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

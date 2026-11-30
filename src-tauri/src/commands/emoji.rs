use tauri::AppHandle;

use super::{blocking, on_main, save};
use crate::bar;
use crate::clipboard;
use crate::state::Persisted;

/// Pastes `text` into the app in front. `copy_only` copies and dismisses the bar instead.
/// Without Accessibility permission it copies and says so, the same as clipboard history.
/// Both wait on the history, so they run on a blocking thread: see the note on threads in
/// `crate::clipboard`.
#[tauri::command]
pub async fn paste_text(app: AppHandle, text: String, copy_only: bool) -> Result<String, String> {
    blocking(move || {
        if copy_only {
            clipboard::copy_text(&text)?;
            on_main(&app, bar::dismiss);
            return Ok("copied".into());
        }
        // The bar is hidden before the paste starts counting, so the app behind it gets the
        // whole wait to take focus back.
        match clipboard::paste_text(&text, || on_main(&app, bar::hide))? {
            clipboard::PasteOutcome::Pasted => Ok("pasted".into()),
            clipboard::PasteOutcome::NeedsPermission => Ok("needsPermission".into()),
        }
    })
    .await
}

/// The skin tone (0–5) and the emoji pasted lately, newest first.
#[tauri::command]
pub async fn save_emoji_prefs(
    app: AppHandle,
    skin: u8,
    recents: Vec<String>,
) -> Result<Persisted, String> {
    save(app, move |persisted| persisted.set_emoji(skin, recents)).await
}

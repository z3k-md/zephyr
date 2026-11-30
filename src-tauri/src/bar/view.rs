//! What the bar can be opened on, and how its page is told.

use serde_json::{Value, json};
use tauri::{AppHandle, Emitter};

use super::LABEL;

/// What the bar opens on, with what goes into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    /// Clipboard history.
    Clipboard,
    /// A view, or a scoped search, by the name its hotkey has for it.
    Named(String),
    /// The search bar with `query` typed in, or with `notice` shown instead: why the text
    /// was refused.
    Input {
        query: String,
        notice: Option<String>,
    },
    /// The Sound view, with this key (master or an app) picked.
    #[cfg_attr(not(windows), allow(dead_code))]
    Sound(Option<String>),
}

impl View {
    /// The event that tells the bar's page to open this view, and what it carries.
    fn message(self) -> (&'static str, Value) {
        match self {
            View::Clipboard => ("clipboard-shown", Value::Null),
            View::Named(name) => ("bar-open", json!(name)),
            View::Input { query, notice } => {
                ("bar-input", json!({ "query": query, "notice": notice }))
            }
            View::Sound(key) => ("sound-open", json!(key)),
        }
    }
}

/// Tells the bar's page what to open.
pub fn open(app: &AppHandle, view: View) {
    let (event, payload) = view.message();
    if let Err(err) = app.emit_to(LABEL, event, payload) {
        log::error!("couldn't tell the bar what to open: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_view_reaches_the_page_as_its_own_event() {
        let input = |query: &str, notice: Option<&str>| View::Input {
            query: query.into(),
            notice: notice.map(Into::into),
        };
        let table = [
            (View::Clipboard, "clipboard-shown", json!(null)),
            (View::Named("notes".into()), "bar-open", json!("notes")),
            (
                View::Named("scope:files".into()),
                "bar-open",
                json!("scope:files"),
            ),
            (
                input("#ff8800", None),
                "bar-input",
                json!({ "query": "#ff8800", "notice": null }),
            ),
            (
                input("", Some("Links can't open the shell")),
                "bar-input",
                json!({ "query": "", "notice": "Links can't open the shell" }),
            ),
            (View::Sound(None), "sound-open", json!(null)),
            (
                View::Sound(Some("master".into())),
                "sound-open",
                json!("master"),
            ),
        ];
        for (view, event, payload) in table {
            assert_eq!(view.clone().message(), (event, payload), "{view:?}");
        }
    }
}

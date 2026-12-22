//! The link to the browser extension: a local WebSocket the extension keeps open, so
//! the bar can ask it to switch to a tab that's already on a page instead of opening the page
//! again (no new tab appears at all). Only browser extensions may connect.

use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;
use tungstenite::{Message, WebSocket};

use crate::util::LogErr;

/// Fixed so the extension knows where to connect.
pub const PORT: u16 = 47391;

struct Client {
    id: u64,
    outbox: Sender<String>,
}

struct Waiting {
    request: u64,
    reply: Sender<bool>,
}

/// Sites blocked while a focus session runs, and when it ends (unix seconds; 0 means none).
struct FocusBlock {
    sites: Vec<String>,
    until: i64,
}

fn clients() -> &'static Mutex<Vec<Client>> {
    static CLIENTS: OnceLock<Mutex<Vec<Client>>> = OnceLock::new();
    CLIENTS.get_or_init(Default::default)
}

fn waiting() -> &'static Mutex<Vec<Waiting>> {
    static WAITING: OnceLock<Mutex<Vec<Waiting>>> = OnceLock::new();
    WAITING.get_or_init(Default::default)
}

fn focus_block() -> &'static Mutex<FocusBlock> {
    static BLOCK: OnceLock<Mutex<FocusBlock>> = OnceLock::new();
    BLOCK.get_or_init(|| {
        Mutex::new(FocusBlock {
            sites: Vec::new(),
            until: 0,
        })
    })
}

fn focus_message(sites: &[String], until: i64) -> String {
    // Not "focus", which asks to switch to a tab: an extension from before blocking would
    // treat this as one.
    json!({ "type": "focusBlock", "sites": sites, "until": until }).to_string()
}

/// Remembers the block and the message clients should hear for it. Send that message
/// before releasing the cache lock, so a later update can't reach a client first.
fn remember(block: &mut FocusBlock, sites: Vec<String>, until: i64) -> String {
    *block = FocusBlock { sites, until };
    focus_message(&block.sites, block.until)
}

/// Tells every connected extension which sites to block until `until` (unix seconds; 0
/// means no focus session is running). Sent while the cache lock is held, so the order
/// clients hear matches the cache. One that connects later is told the same.
pub fn set_focus_sites(sites: Vec<String>, until: i64) {
    let Ok(mut block) = focus_block().lock() else {
        return;
    };
    let message = remember(&mut block, sites, until);
    let Ok(clients) = clients().lock() else {
        return;
    };
    for client in clients.iter() {
        let _ = client.outbox.send(message.clone());
    }
}

fn send_focus(outbox: &Sender<String>) {
    if let Ok(block) = focus_block().lock() {
        let _ = outbox.send(focus_message(&block.sites, block.until));
    }
}

static NEXT: AtomicU64 = AtomicU64::new(1);

pub fn start() {
    let listener = match TcpListener::bind(("127.0.0.1", PORT)) {
        Ok(listener) => listener,
        Err(err) => {
            log::error!("couldn't listen for the browser extension on {PORT}: {err}");
            return;
        }
    };
    std::thread::Builder::new()
        .name("browser-link".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || serve(stream));
            }
        })
        .log_err("couldn't start the browser extension link");
}

/// Zephyr's own extension. The `key` in `extension/manifest.json` fixes its id wherever it's
/// loaded unpacked from; a store listing would get its own id, which belongs here too.
const EXTENSION_IDS: &[&str] = &["akdgnalpenplabkcifocffknemieldni"];

/// How long a connection has to finish the WebSocket handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether a connection comes from Zephyr's extension; web pages and other extensions can't
/// use this socket (it hands out the pages the user opens and what's playing).
fn from_extension(origin: Option<&str>) -> bool {
    origin.is_some_and(|origin| {
        ["chrome-extension://", "extension://"]
            .iter()
            .any(|scheme| {
                origin
                    .strip_prefix(scheme)
                    .is_some_and(|id| EXTENSION_IDS.contains(&id.trim_end_matches('/')))
            })
    })
}

// tungstenite's handshake callback returns its own (large) error type.
#[allow(clippy::result_large_err)]
fn serve(stream: TcpStream) {
    // A connection that never finishes its handshake gives up its thread.
    if stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT)).is_err() {
        return;
    }
    let socket = tungstenite::accept_hdr(
        stream,
        |request: &tungstenite::handshake::server::Request, response| {
            let origin = request
                .headers()
                .get("Origin")
                .and_then(|value| value.to_str().ok());
            if from_extension(origin) {
                Ok(response)
            } else {
                Err(tungstenite::http::Response::builder()
                    .status(403)
                    .body(None)
                    .expect("static response"))
            }
        },
    );
    let Ok(mut socket) = socket else {
        return;
    };
    let _ = socket
        .get_mut()
        .set_read_timeout(Some(Duration::from_millis(250)));
    let (outbox, inbox) = mpsc::channel();
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut clients) = clients().lock() {
        clients.push(Client {
            id,
            outbox: outbox.clone(),
        });
    }
    // After the client is listed, so a session that starts as it connects isn't missed,
    // and this send covers a session already running.
    send_focus(&outbox);
    log::info!("browser extension connected");
    pump(&mut socket, &inbox);
    if let Ok(mut clients) = clients().lock() {
        clients.retain(|client| client.id != id);
    }
    log::info!("browser extension disconnected");
}

/// Sends what's queued, reads what arrives, and pings often enough that the browser keeps
/// the extension's background worker (and so the socket) alive.
fn pump(socket: &mut WebSocket<TcpStream>, inbox: &Receiver<String>) {
    let mut pinged = Instant::now();
    loop {
        while let Ok(text) = inbox.try_recv() {
            if socket.send(Message::text(text)).is_err() {
                return;
            }
        }
        if pinged.elapsed() > Duration::from_secs(20) {
            pinged = Instant::now();
            if socket
                .send(Message::text(json!({ "type": "ping" }).to_string()))
                .is_err()
            {
                return;
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => received(text.as_str()),
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(tungstenite::Error::Io(err))
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return,
        }
    }
}

fn received(text: &str) {
    let Ok(message) = serde_json::from_str::<Value>(text) else {
        return;
    };
    if message["type"] == "focused"
        && let Some(request) = message["id"].as_u64()
        && let Ok(waiting) = waiting().lock()
        && let Some(wait) = waiting.iter().find(|wait| wait.request == request)
    {
        let _ = wait.reply.send(message["found"].as_bool().unwrap_or(false));
    }
}

/// Asks the extension to switch to a tab already on `url`. `Some(true)` when it did,
/// `Some(false)` when no tab is on that page, `None` when no extension is connected (or it
/// didn't answer in time).
pub fn focus(url: &str) -> Option<bool> {
    ask(json!({ "type": "focus", "url": url }))
}

/// Opens a web address (a bookmark) in the default browser and closes the bar.
pub fn open(app: &AppHandle, url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only web addresses open from here".into());
    }
    // The browser extension switches to a tab already on the page, with no new tab.
    // When it isn't connected, the page opens through the local hand-off link, which the
    // extension can still catch (or which simply redirects without it).
    let found = focus(&url);
    if found == Some(true) {
        crate::bar::hide(app);
        return Ok(());
    }
    let port = crate::handoff::port();
    let target = if port > 0 && found.is_none() {
        format!(
            "http://127.0.0.1:{port}/zephyr/open?u={}",
            urlencoding::encode(&url)
        )
    } else {
        url
    };
    app.opener()
        .open_url(&target, None::<&str>)
        .map_err(|err| err.to_string())?;
    crate::bar::hide(app);
    Ok(())
}

/// Asks the extension to switch to the tab playing media: the audible one, or the one whose
/// title has the track's title when it's paused. Answers as [`focus`] does.
pub fn focus_playing(title: &str) -> Option<bool> {
    ask(json!({ "type": "focusPlaying", "title": title }))
}

/// Sends a request to every connected browser and waits briefly for one to say it found
/// the tab.
fn ask(mut message: Value) -> Option<bool> {
    let outboxes: Vec<Sender<String>> = clients()
        .lock()
        .ok()?
        .iter()
        .map(|client| client.outbox.clone())
        .collect();
    if outboxes.is_empty() {
        return None;
    }
    let request = NEXT.fetch_add(1, Ordering::SeqCst);
    let (reply, answer) = mpsc::channel();
    waiting().lock().ok()?.push(Waiting { request, reply });
    message["id"] = json!(request);
    let message = message.to_string();
    for outbox in &outboxes {
        let _ = outbox.send(message.clone());
    }
    // Every connected browser answers; any one that has the tab wins.
    let deadline = Instant::now() + Duration::from_millis(600);
    let mut answered = 0;
    let mut found = None;
    while answered < outboxes.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        match answer.recv_timeout(left) {
            Ok(true) => {
                found = Some(true);
                break;
            }
            Ok(false) => {
                answered += 1;
                found = Some(false);
            }
            Err(_) => break,
        }
    }
    if let Ok(mut waiting) = waiting().lock() {
        waiting.retain(|wait| wait.request != request);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_zephyrs_extension_may_connect() {
        assert!(from_extension(Some(
            "chrome-extension://akdgnalpenplabkcifocffknemieldni"
        )));
        assert!(from_extension(Some(
            "chrome-extension://akdgnalpenplabkcifocffknemieldni/"
        )));
        assert!(from_extension(Some(
            "extension://akdgnalpenplabkcifocffknemieldni"
        )));
        assert!(!from_extension(Some("chrome-extension://abcdefghijklmnop")));
        assert!(!from_extension(Some(
            "chrome-extension://akdgnalpenplabkcifocffknemieldnix"
        )));
        assert!(!from_extension(Some(
            "moz-extension://akdgnalpenplabkcifocffknemieldni"
        )));
        assert!(!from_extension(Some(
            "https://chrome-extension://akdgnalpenplabkcifocffknemieldni"
        )));
        assert!(!from_extension(Some("https://evil.example")));
        assert!(!from_extension(Some("null")));
        assert!(!from_extension(None));
    }

    #[test]
    fn clients_hear_updates_in_the_order_the_cache_takes_them() {
        let mut block = FocusBlock {
            sites: Vec::new(),
            until: 0,
        };
        let session = remember(&mut block, vec!["youtube.com".into()], 5_000);
        assert_eq!(session, focus_message(&["youtube.com".into()], 5_000));
        assert_eq!(block.sites, vec!["youtube.com".to_string()]);
        assert_eq!(block.until, 5_000);
        let cleared = remember(&mut block, Vec::new(), 0);
        assert_eq!(cleared, focus_message(&[], 0));
        assert!(block.sites.is_empty());
        assert_eq!(block.until, 0);
    }
}

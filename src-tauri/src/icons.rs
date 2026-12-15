//! App icons for the bar's rows, extracted once per app and size and cached as PNG in the
//! cache folder. Each platform supplies `extract`; where there is none yet, rows keep the
//! generic glyph.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

static DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn init(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = DIR.set(dir);
}

/// The icon for an app id (an AppUserModelID on Windows) as a `data:` URL, at `size` pixels.
/// Slow on a miss, so callers run it off the UI thread.
pub fn app_icon(app_id: &str, size: u32) -> Option<String> {
    // Steam games bring their own icon from Steam's art cache.
    if let Some(game) = app_id.strip_prefix(crate::steam::ID_PREFIX) {
        return crate::steam::icon(game);
    }
    let size = size.clamp(16, 256);
    let stamp = stamp(app_id);
    let key = hex(&Sha256::digest(
        format!("{app_id}\n{size}\n{stamp}").as_bytes(),
    ));
    let cached = DIR.get().map(|dir| dir.join(format!("{key}.png")));
    let png = match cached.as_ref().and_then(|path| std::fs::read(path).ok()) {
        Some(png) => png,
        None => {
            let png = extract(app_id, size)?;
            if let Some(path) = &cached {
                write_atomic(path, &png);
            }
            png
        }
    };
    Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
}

/// When the app on disk last changed, so an update that brings a new icon misses the cache
/// instead of showing the old one forever. A macOS bundle's Info.plist is rewritten by every
/// install; a lone program is its own file. Ids with no file behind them (Windows Start menu
/// apps) give an empty stamp and keep their first icon.
fn stamp(app_id: &str) -> String {
    let path = Path::new(app_id.strip_prefix("exe:").unwrap_or(app_id));
    [path.join("Contents/Info.plist"), path.to_path_buf()]
        .iter()
        .find_map(|file| {
            std::fs::metadata(file)
                .and_then(|meta| meta.modified())
                .ok()
        })
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|age| age.as_nanos().to_string())
        .unwrap_or_default()
}

/// The site icon for a page (`https://www.google.com/search?q=x` gives Google's) as a `data:`
/// URL, fetched once per host and kept on disk. Asks Google's favicon service for a crisp 64 px
/// image, then the site's own /favicon.ico.
pub async fn site_icon(url: &str) -> Option<String> {
    let host = url::Url::parse(url).ok()?.host_str()?.to_string();
    let key = hex(&Sha256::digest(format!("site\n{host}").as_bytes()));
    let cached = DIR.get().map(|dir| dir.join(format!("{key}.site")));
    if let Some(saved) = cached.as_ref().and_then(|path| std::fs::read(path).ok()) {
        return Some(String::from_utf8_lossy(&saved).into_owned());
    }
    let client = crate::util::http();
    let sources = [
        format!("https://www.google.com/s2/favicons?domain={host}&sz=64"),
        format!("https://{host}/favicon.ico"),
    ];
    for source in sources {
        let Ok(response) = client
            .get(&source)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
        else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let kind = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("image/png")
            .split(';')
            .next()
            .unwrap_or("image/png")
            .trim()
            .to_string();
        let Ok(bytes) = response.bytes().await else {
            continue;
        };
        if bytes.is_empty() || !kind.starts_with("image/") {
            continue;
        }
        let url = format!("data:{kind};base64,{}", STANDARD.encode(&bytes));
        if let Some(path) = &cached {
            write_atomic(path, url.as_bytes());
        }
        return Some(url);
    }
    None
}

/// Writes through a synced temp file, so a crash or a second thread caching the same icon
/// never leaves half a file that later reads as the icon. Unlike `util::write_atomic` the
/// temp file is this write's own, since two lookups of one icon can save it at once.
fn write_atomic(path: &Path, data: &[u8]) {
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    if crate::util::write_synced(&tmp, data)
        .and_then(|()| std::fs::rename(&tmp, path))
        .is_err()
    {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(windows)]
fn extract(app_id: &str, size: u32) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits,
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, IBindCtx};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY,
    };
    use windows::core::PCWSTR;

    // The same item Explorer launches the app from, so packaged and desktop apps both work;
    // `exe:<path>` is a running program that isn't in the app list (an open window's owner).
    let item = match app_id.strip_prefix("exe:") {
        Some(program) => program.to_string(),
        None => format!("shell:AppsFolder\\{app_id}"),
    };
    let path: Vec<u16> = item.encode_utf16().chain(Some(0)).collect();
    unsafe {
        // Already initialized on this thread is fine; the shell works in either apartment.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None::<&IBindCtx>).ok()?;
        let side = size as i32;
        let bitmap = factory
            .GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY)
            .ok()?;

        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                biHeight: -side, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (size * size * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(
            dc,
            bitmap,
            0,
            size,
            Some(bgra.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        if rows != side {
            return None;
        }
        encode(&unpremultiply(bgra), size)
    }
}

/// The app bundle's icon as Finder draws it (asset catalogs and .icns alike), rendered at
/// `size` pixels. `app_id` is the bundle's path.
#[cfg(target_os = "macos")]
fn extract(app_id: &str, size: u32) -> Option<Vec<u8>> {
    use objc2::AnyThread;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

    if !std::path::Path::new(app_id).exists() {
        return None;
    }
    objc2::rc::autoreleasepool(|_| {
        let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(app_id));
        let side = f64::from(size);
        image.setSize(NSSize::new(side, side));
        let mut rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(side, side));
        // SAFETY: `rect` outlives the call, and no hints are passed.
        let cg = unsafe { image.CGImageForProposedRect_context_hints(&mut rect, None, None) }?;
        let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg);
        rep.setSize(NSSize::new(side, side));
        // SAFETY: an empty properties dictionary is valid for PNG.
        let png = unsafe {
            rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
        }?;
        Some(png.to_vec())
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn extract(_app_id: &str, _size: u32) -> Option<Vec<u8>> {
    None
}

/// A file's icon as PNG bytes, for the picture that follows the pointer in a drag.
pub fn file_icon_png(path: &str, size: u32) -> Option<Vec<u8>> {
    if cfg!(windows) {
        extract(&format!("exe:{path}"), size)
    } else {
        extract(path, size)
    }
}

/// The shell hands back premultiplied BGRA; PNG wants straight RGBA.
#[cfg_attr(not(windows), allow(dead_code))]
fn unpremultiply(mut bgra: Vec<u8>) -> Vec<u8> {
    for pixel in bgra.as_chunks_mut::<4>().0.iter_mut() {
        let [blue, green, red, alpha] = *pixel;
        let straight = |channel: u8| match alpha {
            0 => 0,
            255 => channel,
            _ => ((channel as u32 * 255 + alpha as u32 / 2) / alpha as u32).min(255) as u8,
        };
        *pixel = [straight(red), straight(green), straight(blue), alpha];
    }
    bgra
}

#[cfg(windows)]
fn encode(rgba: &[u8], size: u32) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiplied_pixels_come_out_straight() {
        // Half-transparent pure red, premultiplied: red 128 at alpha 128.
        assert_eq!(unpremultiply(vec![0, 0, 128, 128]), vec![255, 0, 0, 128]);
        assert_eq!(unpremultiply(vec![10, 20, 30, 0]), vec![0, 0, 0, 0]);
        assert_eq!(unpremultiply(vec![10, 20, 30, 255]), vec![30, 20, 10, 255]);
    }

    #[test]
    fn an_updated_app_gets_a_new_stamp() {
        let app = std::env::temp_dir().join(format!("zephyr-icons-{}.app", std::process::id()));
        let plist = app.join("Contents/Info.plist");
        std::fs::create_dir_all(plist.parent().unwrap()).unwrap();
        std::fs::write(&plist, "old").unwrap();
        let file = std::fs::File::options().write(true).open(&plist).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
            .unwrap();
        let before = stamp(app.to_str().unwrap());
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(2))
            .unwrap();
        let after = stamp(app.to_str().unwrap());
        std::fs::remove_dir_all(&app).unwrap();

        assert_ne!(before, "");
        assert_ne!(before, after);
        assert_eq!(stamp("Microsoft.Windows.Explorer"), "");
    }

    #[cfg(windows)]
    #[test]
    fn extracts_an_icon_for_a_start_menu_app() {
        // File Explorer is on every PC under this id.
        let png = extract("Microsoft.Windows.Explorer", 32).expect("an icon");
        assert!(png.starts_with(b"\x89PNG"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn extracts_an_icon_for_an_app_bundle() {
        // Finder is on every Mac at this path.
        let png = extract("/System/Library/CoreServices/Finder.app", 64).expect("an icon");
        assert!(png.starts_with(b"\x89PNG"));
        assert!(extract("/Applications/Nothing Here.app", 64).is_none());
    }
}

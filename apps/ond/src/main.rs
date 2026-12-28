//! Ond: a native Navidrome client.
//!
//! Login → sync into the local db → browse → play through the audio engine,
//! with the UI thread never blocking.

// A release build on Windows is a GUI app: no console window behind it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod analyze;
mod app;
mod art;
mod bridge;
mod convert;
mod failure;
mod favorites;
mod fmt;
mod folder;
mod keys;
mod local;
mod lyrics;
mod managed;
mod memo;
mod menu;
mod momentum;
mod nav;
#[cfg(test)]
mod no_emoji;
mod now_playing;
mod output;
mod playback;
mod player;
mod prefs;
mod queue;
mod search;
mod settings;
mod source;
mod storage;
mod store;
mod sync;
#[cfg(test)]
mod test_tracks;
mod tracks;
mod updates;
mod visuals;
mod widgets;
mod window;

use shell::{chrome, csd, icons, theme};

fn main() -> eframe::Result {
    // SAFETY: nothing has started a thread yet.
    let token = unsafe { shell::launch::take_token() };
    if let Some(token) = token {
        shell::launch::note(token);
    }
    shell::updates::install::wait_for_predecessor().map_err(|error| eframe::Error::AppCreation(Box::new(error)))?;
    init_logging();

    // Reopen in the mode (and place) the app was left in.
    let (windows, zoom) = settings::Paths::resolve()
        .ok()
        .map(|p| {
            let mut s = settings::Settings::read(&p.config_file).unwrap_or_default();
            managed::Managed::lay_over(&p.config_file, &mut s);
            (s.window, s.zoom)
        })
        .unwrap_or((Default::default(), shell::zoom::DEFAULT));
    let options = eframe::NativeOptions {
        // The app id names the window for Wayland and X11 desktops, which match it
        // to `dev.solidsilver.ond.desktop` for the dock and taskbar icon.
        viewport: windows
            .plan()
            .builder(egui::ViewportBuilder::default().with_icon(window_icon()).with_app_id("dev.solidsilver.ond"), shell::zoom::factor(zoom)),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native("Ond", options, Box::new(|cc| Ok(Box::new(app::OndApp::new(cc)?))))
}

/// Logs to stderr from a terminal; launched as an app (Finder, Dock, a desktop
/// launcher) there is no terminal, so logs go to `ond.log` in [`log_dir`],
/// rotated once it passes 5 MB.
fn init_logging() {
    use std::io::IsTerminal;
    let filter = || tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,wgpu=warn,naga=warn".into());
    if !std::io::stderr().is_terminal()
        && let Some(file) = log_file()
    {
        tracing_subscriber::fmt().with_env_filter(filter()).with_ansi(false).with_writer(std::sync::Mutex::new(file)).init();
        return;
    }
    tracing_subscriber::fmt().with_env_filter(filter()).init();
}

fn log_file() -> Option<std::fs::File> {
    const MAX: u64 = 5 * 1024 * 1024;
    let dir = log_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("ond.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX) {
        let _ = std::fs::rename(&path, dir.join("ond.log.1"));
    }
    std::fs::OpenOptions::new().create(true).append(true).open(path).ok()
}

/// `~/Library/Logs/Ond` on macOS, `~/.local/state/ond/logs` on Linux,
/// `%LOCALAPPDATA%\solidsilver\ond\data\logs` on Windows.
fn log_dir() -> Option<std::path::PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(directories::BaseDirs::new()?.home_dir().join("Library/Logs/Ond"));
    }
    let dirs = directories::ProjectDirs::from("dev", "solidsilver", "ond")?;
    Some(dirs.state_dir().unwrap_or(dirs.data_local_dir()).join("logs"))
}

/// The window icon (and the Dock's under `cargo run` on macOS, where the
/// artwork keeps Apple's padding).
fn window_icon() -> egui::IconData {
    let png: &[u8] = if cfg!(target_os = "macos") {
        include_bytes!("../../../packaging/macos/icon-256.png")
    } else {
        include_bytes!("../../../packaging/linux/hicolor/256x256/apps/dev.solidsilver.ond.png")
    };
    eframe::icon_data::from_png_bytes(png).unwrap_or_default()
}

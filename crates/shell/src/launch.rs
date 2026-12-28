//! Telling the desktop that an app it launched is up (Linux, on Wayland).
//!
//! The desktop entries say `StartupNotify=true`, so a launch gets feedback at
//! once: Phosh covers the last app with a splash, GNOME shows a busy pointer.
//! In return the app is handed a token, and the feedback stays until a window
//! gives it back or a timeout of several seconds runs out. eframe makes the
//! window and has no way to pass the token on, so it's done here, on eframe's
//! own Wayland connection. Given before the window's first picture, the
//! compositor holds it until there's something to show.
//!
//! [`take_token`] goes first in `main`, and [`finish`] runs every frame. A
//! launch that ends by handing its work to a running copy passes its token
//! along for that copy to [`note`], which also brings its window forward.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::sync::{Mutex, PoisonError};

static TOKEN: Mutex<Option<String>> = Mutex::new(None);

/// Longer than any desktop's token; it goes over the wire in one message.
const MAX: usize = 1024;

/// Takes this launch's token out of the environment, so nothing the app
/// starts later passes it off as its own.
///
/// # Safety
///
/// Changes the environment: call it from `main` before any other thread runs.
pub unsafe fn take_token() -> Option<String> {
    let mut token = None;
    // The second is X11's name for it, which some launchers still set alone.
    for name in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        token = token.or_else(|| std::env::var(name).ok().filter(|t| valid(t)));
        // SAFETY: the caller promises no other thread is running.
        unsafe { std::env::remove_var(name) };
    }
    token
}

/// Whether `token` could be one a desktop made.
pub fn valid(token: &str) -> bool {
    !token.is_empty() && token.len() <= MAX && !token.contains(char::is_control)
}

/// Keeps a token for the next frame's [`finish`].
pub fn note(token: String) {
    *TOKEN.lock().unwrap_or_else(PoisonError::into_inner) = Some(token);
}

/// Gives a waiting token back through the app's window, once.
pub fn finish(window: &(impl HasWindowHandle + HasDisplayHandle)) {
    let Some(token) = TOKEN.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
    #[cfg(target_os = "linux")]
    if let Err(e) = wayland::activate(window, token) {
        tracing::debug!("couldn't tell the desktop the app is up: {e}");
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (window, token);
}

#[cfg(target_os = "linux")]
mod wayland {
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use std::error::Error;
    use std::sync::OnceLock;
    use wayland_backend::client::{Backend, ObjectId};
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::{wl_registry::WlRegistry, wl_surface::WlSurface};
    use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

    pub fn activate(window: &(impl HasWindowHandle + HasDisplayHandle), token: String) -> Result<(), Box<dyn Error>> {
        let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(handle)) = (window.display_handle()?.as_raw(), window.window_handle()?.as_raw())
        else {
            return Err("not a Wayland window".into());
        };
        // Kept for good: the registry can't be destroyed, and the compositor
        // goes on sending it events (a monitor plugged in, say).
        static BOUND: OnceLock<(Connection, XdgActivationV1)> = OnceLock::new();
        let (connection, activation) = match BOUND.get() {
            Some(bound) => bound,
            None => {
                // SAFETY: the handle is a live wl_display, eframe's one
                // connection, which it keeps until the app has ended.
                let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
                let connection = Connection::from_backend(backend);
                let (globals, queue) = registry_queue_init::<Quiet>(&connection)?;
                let activation = globals.bind(&queue.handle(), 1..=1, ())?;
                BOUND.get_or_init(|| (connection, activation))
            }
        };
        // SAFETY: the handle is a live wl_surface for as long as `window` is
        // borrowed.
        let surface = unsafe { ObjectId::from_ptr(WlSurface::interface(), handle.surface.as_ptr().cast()) }?;
        activation.activate(token, &WlSurface::from_id(connection, surface)?);
        connection.flush()?;
        Ok(())
    }

    /// Nothing that comes back needs an answer.
    struct Quiet;

    impl Dispatch<WlRegistry, GlobalListContents> for Quiet {
        fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }

    impl Dispatch<XdgActivationV1, ()> for Quiet {
        fn event(_: &mut Self, _: &XdgActivationV1, _: <XdgActivationV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_a_desktop_could_have_made_counts_as_a_token() {
        assert!(valid("gnome-shell/Rede/1234-0-phone_TIME5678"));
        assert!(valid("6f1c1a52-7b0e-4c86-9d2f-0f3c4b1f2a10"));
        assert!(!valid(""));
        assert!(!valid("one\ntwo"));
        assert!(!valid("nul\0"));
        assert!(!valid(&"x".repeat(MAX + 1)));
    }
}

//! The XDG Inhibit portal over the session bus. Each [`Bus`] is a connection
//! of its own, never shared: the portal ties an inhibitor to its owner's
//! connection, so dropping this one lets go of everything taken over it and
//! nothing else.

use super::{Connect, Link};
use std::collections::HashMap;
use std::time::Duration;
use zbus::blocking::{Connection, connection};
use zbus::zvariant::{OwnedObjectPath, Value};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
/// The portal's flag for suspend (logout is 1, switching user 2, idle 8).
const SUSPEND: u32 = 4;

/// Opens private connections to the session bus.
pub struct Session;

impl Connect for Session {
    type Link = Bus;
    fn connect(&mut self, timeout: Duration) -> Result<Bus, String> {
        let bus = connection::Builder::session().and_then(|b| b.method_timeout(timeout).build()).map_err(|e| e.to_string())?;
        Ok(Bus(bus))
    }
}

pub struct Bus(Connection);

impl Link for Bus {
    /// The request the portal handed back; closing it ends the inhibitor.
    type Handle = OwnedObjectPath;

    fn inhibit(&self, reason: &str) -> Result<OwnedObjectPath, String> {
        let options = HashMap::from([("reason", Value::from(reason))]);
        // No parent window: the request comes from a worker, and the portal
        // shows nothing for an inhibitor anyway.
        let reply =
            self.0.call_method(Some(PORTAL), PATH, Some("org.freedesktop.portal.Inhibit"), "Inhibit", &("", SUSPEND, options)).map_err(|e| e.to_string())?;
        reply.body().deserialize::<OwnedObjectPath>().map_err(|e| e.to_string())
    }

    fn close(&self, handle: OwnedObjectPath) -> Result<(), String> {
        self.0.call_method(Some(PORTAL), handle.as_str(), Some("org.freedesktop.portal.Request"), "Close", &()).map(drop).map_err(|e| e.to_string())
    }
}

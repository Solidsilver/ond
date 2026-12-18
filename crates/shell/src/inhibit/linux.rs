//! The XDG Inhibit portal over the session bus. The connection opens at the
//! first request and stays open: the portal ties an inhibitor to its owner's
//! connection, so closing it would let go as well.

use super::Inhibitor;
use std::collections::HashMap;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, Value};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
/// The portal's flag for suspend (logout is 1, switching user 2, idle 8).
const SUSPEND: u32 = 4;

pub struct Portal {
    reason: &'static str,
    bus: Option<Connection>,
    /// The request the portal handed back; closing it ends the inhibitor.
    handle: Option<OwnedObjectPath>,
}

impl Portal {
    pub fn new(reason: &'static str) -> Self {
        Self { reason, bus: None, handle: None }
    }
}

impl Inhibitor for Portal {
    fn acquire(&mut self) -> Result<(), String> {
        let bus = match &self.bus {
            Some(bus) => bus,
            None => self.bus.insert(Connection::session().map_err(|e| e.to_string())?),
        };
        let options = HashMap::from([("reason", Value::from(self.reason))]);
        // No parent window: the request comes from a worker, and the portal
        // shows nothing for an inhibitor anyway.
        let reply =
            bus.call_method(Some(PORTAL), PATH, Some("org.freedesktop.portal.Inhibit"), "Inhibit", &("", SUSPEND, options)).map_err(|e| e.to_string())?;
        self.handle = Some(reply.body().deserialize::<OwnedObjectPath>().map_err(|e| e.to_string())?);
        Ok(())
    }

    fn release(&mut self) {
        let (Some(bus), Some(handle)) = (&self.bus, self.handle.take()) else { return };
        if let Err(e) = bus.call_method(Some(PORTAL), handle.as_str(), Some("org.freedesktop.portal.Request"), "Close", &()) {
            tracing::debug!("inhibit: closing the request: {e}");
        }
    }
}

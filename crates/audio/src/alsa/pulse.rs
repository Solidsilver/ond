//! Which output the sound server plays us on, asked of the server itself.
//!
//! In Normal mode the music goes to PulseAudio (or PipeWire, whose
//! pipewire-pulse speaks the same protocol), and the server decides where it
//! comes out: the phone's speaker, headphones, or earbuds in another room
//! that happened to connect. ALSA and cpal only see `default`. So a
//! [`Watcher`] connects to the server's socket as a client of its own,
//! subscribes to its events, and keeps the name of the output that our stream
//! is on. With no stream open that's the server's default output, where one
//! would go.
//!
//! The protocol is spoken in Rust (the `pulseaudio` crate's messages over a
//! blocking socket) rather than through libpulse: nothing more to link, so a
//! machine without PulseAudio starts Ond just the same, and nothing to add to
//! the Flatpak, Nix and distribution builds.
//!
//! It all happens on one thread, asleep in a read unless something changed
//! at the server. Without a server (none installed, not running, restarting)
//! the name is unknown, which is said as it is; the thread looks again after
//! a while, longer each time, and at once when Ond opens a stream. Nothing
//! waits for it, at the start or at the end.

use crate::device::{DeviceKind, PlayingOn};
use crossbeam_channel::{Receiver, bounded};
use pulseaudio::protocol::port_info::{PortInfo, PortType};
use pulseaudio::protocol::{
    AuthParams, AuthReply, Command, CommandReply, CommandTag, MAX_VERSION, Prop, Props, ProtocolError, ServerInfo, SetClientNameReply, SinkInfo, SinkInfoList,
    SinkInputInfo, SinkInputInfoList, SubscriptionMask, TagStructReader, read_descriptor, write_command_message,
};
use std::io::{BufReader, Cursor, Read};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

/// Between tries to connect: doubled from the first to the last.
const RETRY: (Duration, Duration) = (Duration::from_millis(250), Duration::from_secs(60));
/// A connection that lasted this long worked: the next try comes soon.
const SETTLED: Duration = Duration::from_secs(5);
/// How long the server gets to answer.
const ANSWER: Duration = Duration::from_secs(5);
/// Changes come in bunches (a stream moves, the old output goes idle): wait
/// this long for the rest before asking how things are.
const BUNCH: Duration = Duration::from_millis(60);
/// The cookie's only length: the server hangs up on any other.
const COOKIE: usize = 256;
/// No honest message is larger.
const MAX_MESSAGE: u32 = 4 * 1024 * 1024;

/// Keeps the output's name up to date on its own thread until it's dropped.
pub(super) struct Watcher {
    shared: Arc<Shared>,
    /// Disconnects when the thread has ended.
    ended: Receiver<()>,
}

#[derive(Default)]
struct Shared {
    link: Mutex<Link>,
    wake: Condvar,
}

#[derive(Default)]
struct Link {
    on: Option<PlayingOn>,
    /// `on` is where a stream of ours is, not where one would go.
    ours: bool,
    /// To end a read from the server.
    socket: Option<UnixStream>,
    quit: bool,
    /// Don't wait out the time to the next try.
    hurry: bool,
}

impl Shared {
    fn link(&self) -> MutexGuard<'_, Link> {
        self.link.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Watcher {
    /// Watches the server the environment names, as libpulse finds it.
    pub(super) fn start() -> Self {
        Self::on(socket_paths)
    }

    /// Watches the first server to answer on one of `paths`, asked for anew
    /// for each try.
    fn on(paths: impl Fn() -> Vec<PathBuf> + Send + 'static) -> Self {
        let shared = Arc::<Shared>::default();
        let (tx, ended) = bounded::<()>(0);
        let theirs = shared.clone();
        let spawned = thread::Builder::new().name("output-name".into()).spawn(move || {
            run(&theirs, paths);
            drop(tx);
        });
        if let Err(e) = spawned {
            tracing::warn!("can't watch the sound server: {e}");
        }
        Self { shared, ended }
    }

    /// The output our stream plays on, or would, if the server has said.
    pub(super) fn playing_on(&self) -> Option<PlayingOn> {
        self.shared.link().on.clone()
    }

    /// The output a stream of ours is on; `None` without one.
    pub(super) fn stream_on(&self) -> Option<PlayingOn> {
        let link = self.shared.link();
        link.on.clone().filter(|_| link.ours)
    }

    /// A stream is about to open, so there may be a server by now.
    pub(super) fn look_again(&self) {
        let mut link = self.shared.link();
        if link.socket.is_none() {
            link.hurry = true;
            self.shared.wake.notify_all();
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        {
            let mut link = self.shared.link();
            link.quit = true;
            if let Some(socket) = &link.socket {
                let _ = socket.shutdown(std::net::Shutdown::Both);
            }
            self.shared.wake.notify_all();
        }
        // A moment, not for as long as it takes: it holds nothing that
        // outlives the process.
        let _ = self.ended.recv_timeout(Duration::from_millis(200));
    }
}

fn run(shared: &Shared, paths: impl Fn() -> Vec<PathBuf>) {
    let mut wait = RETRY.0;
    loop {
        let began = Instant::now();
        match paths().iter().find_map(|p| UnixStream::connect(p).ok()) {
            Some(socket) => {
                let ours = socket.try_clone();
                {
                    let mut link = shared.link();
                    if link.quit {
                        return;
                    }
                    link.socket = ours.ok();
                }
                let ended = watch(shared, socket);
                let mut link = shared.link();
                (link.on, link.ours, link.socket) = (None, false, None);
                if let (Err(e), false) = (ended, link.quit) {
                    tracing::debug!("the sound server's connection ended: {e}");
                }
            }
            None => tracing::debug!("no PulseAudio server to ask about the output"),
        }
        if began.elapsed() >= SETTLED {
            wait = RETRY.0;
        }
        let mut link = shared.link();
        let until = Instant::now() + wait;
        while !link.quit && !link.hurry {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            link = shared.wake.wait_timeout(link, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        if link.quit {
            return;
        }
        wait = if std::mem::take(&mut link.hurry) { RETRY.0 } else { (wait * 2).min(RETRY.1) };
    }
}

/// Follows the server on `socket` until the connection ends.
fn watch(shared: &Shared, socket: UnixStream) -> Result<(), ProtocolError> {
    let me = Me::this_process();
    let mut server = Server::greet(socket)?;
    loop {
        let (on, ours) = server.playing_on(&me)?;
        {
            let mut link = shared.link();
            if link.on != on {
                tracing::debug!("the sound server plays us on {on:?}");
                link.on = on;
            }
            link.ours = ours;
        }
        while !server.changed {
            server.wait()?;
        }
        thread::sleep(BUNCH);
    }
}

/// A connection to the server, past its handshake and subscribed to changes.
struct Server {
    socket: BufReader<UnixStream>,
    version: u16,
    tag: u32,
    /// Something changed since the server was last asked.
    changed: bool,
}

impl Server {
    fn greet(socket: UnixStream) -> Result<Self, ProtocolError> {
        socket.set_write_timeout(Some(ANSWER))?;
        let mut server = Self { socket: BufReader::new(socket), version: MAX_VERSION, tag: 0, changed: false };
        // The server knows a local client by its user; the cookie is for the rest.
        let cookie = cookie(cookie_path().as_deref());
        let auth: AuthReply = server.ask(&Command::Auth(AuthParams { version: MAX_VERSION, supports_shm: false, supports_memfd: false, cookie }))?;
        server.version = auth.version.min(MAX_VERSION);
        let mut props = Props::new();
        props.set(Prop::ApplicationName, c"Ond output name");
        let _: SetClientNameReply = server.ask(&Command::SetClientName(props))?;
        server.request(&Command::Subscribe(SubscriptionMask::SINK | SubscriptionMask::SINK_INPUT | SubscriptionMask::SERVER))?;
        Ok(server)
    }

    /// The output `me` plays on, or would play on, and whether it has a
    /// stream there.
    fn playing_on(&mut self, me: &Me) -> Result<(Option<PlayingOn>, bool), ProtocolError> {
        let info: ServerInfo = self.ask(&Command::GetServerInfo)?;
        // Changes announced before this answer are in the ones to come.
        self.changed = false;
        let streams: SinkInputInfoList = self.ask(&Command::GetSinkInputInfoList)?;
        let sinks: SinkInfoList = self.ask(&Command::GetSinkInfoList)?;
        let stream = our_stream(&streams, me);
        let sink = match stream {
            Some(stream) => sinks.iter().find(|s| s.index == stream.sink_index),
            None => info.default_sink_name.and_then(|name| sinks.iter().find(|s| s.name == name)),
        };
        Ok((sink.map(describe), stream.is_some()))
    }

    fn ask<T: CommandReply>(&mut self, command: &Command) -> Result<T, ProtocolError> {
        let version = self.version;
        let answer = self.request(command)?;
        let mut body = Cursor::new(answer.as_slice());
        TagStructReader::new(&mut body, version).read()
    }

    /// Sends `command` and returns its answer, what follows the tags.
    fn request(&mut self, command: &Command) -> Result<Vec<u8>, ProtocolError> {
        self.tag += 1;
        self.socket.get_ref().set_read_timeout(Some(ANSWER))?;
        write_command_message(self.socket.get_mut(), self.tag, command, self.version)?;
        loop {
            if let Some((tag, answer)) = self.read()?
                && tag == self.tag
            {
                self.socket.get_ref().set_read_timeout(None)?;
                return Ok(answer);
            }
        }
    }

    /// Waits for the server to say something without being asked.
    fn wait(&mut self) -> Result<(), ProtocolError> {
        self.read().map(drop)
    }

    /// The next message: an answer and the tag of its request, or `None` for
    /// anything else.
    fn read(&mut self) -> Result<Option<(u32, Vec<u8>)>, ProtocolError> {
        let head = read_descriptor(&mut self.socket)?;
        if head.length > MAX_MESSAGE {
            return Err(ProtocolError::Invalid(format!("a message of {} bytes", head.length)));
        }
        let mut body = vec![0; head.length as usize];
        self.socket.read_exact(&mut body)?;
        // Sound, not a command: never sent to a client without a stream.
        if head.channel != u32::MAX {
            return Ok(None);
        }
        let mut at = Cursor::new(body.as_slice());
        let mut message = TagStructReader::new(&mut at, self.version);
        let (kind, tag): (u32, u32) = (message.read_u32()?, message.read_u32()?);
        match kind {
            k if k == CommandTag::Reply as u32 => Ok(Some((tag, body.split_off(at.position() as usize)))),
            k if k == CommandTag::Error as u32 => Err(ProtocolError::ServerError(message.read_enum()?)),
            k if k == CommandTag::SubscribeEvent as u32 => {
                self.changed = true;
                Ok(None)
            }
            _ => Ok(None),
        }
    }
}

/// How our own streams are told from others: the process id and the program's
/// name, which libpulse and PipeWire attach to each. The id alone won't do:
/// each Flatpak has its own numbering, and two can have the same.
struct Me {
    pid: String,
    program: Option<String>,
}

impl Me {
    fn this_process() -> Self {
        let exe = std::env::current_exe().ok();
        let program = exe.and_then(|p| Some(p.file_name()?.to_str()?.trim_end_matches(" (deleted)").to_owned()));
        Self { pid: std::process::id().to_string(), program }
    }

    fn owns(&self, props: &Props) -> bool {
        text(props, Prop::ApplicationProcessId).as_ref() == Some(&self.pid)
            && text(props, Prop::ApplicationProcessBinary).is_none_or(|b| self.program.as_deref().is_none_or(|p| b.trim_end_matches(" (deleted)") == p))
    }
}

/// Our stream: the one playing, when there are more, else the newest.
fn our_stream<'a>(streams: &'a [SinkInputInfo], me: &Me) -> Option<&'a SinkInputInfo> {
    streams.iter().filter(|s| me.owns(&s.props)).max_by_key(|s| (!s.corked, s.index))
}

fn text(props: &Props, prop: Prop) -> Option<String> {
    let bytes = props.get(prop)?;
    let text = String::from_utf8_lossy(bytes.strip_suffix(b"\0").unwrap_or(bytes));
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// An output in the words its user would use. A headset is known by its own
/// name. A built-in output is known by its socket ("Speaker", "Headphones"),
/// since its device is only the sound chip; a USB or network device by its
/// own name again, without the profile PulseAudio appends ("Analog Stereo").
fn describe(sink: &SinkInfo) -> PlayingOn {
    let internal = sink.name.to_string_lossy();
    let prop = |p| text(&sink.props, p).unwrap_or_default();
    let device = sink.description.as_ref().map(|d| d.to_string_lossy().trim().to_owned()).filter(|d| !d.is_empty());
    let port = sink.ports.get(sink.active_port);

    // A phone can play Bluetooth through its sound chip, on an output that is
    // the chip's in everything but its icon ("audio-headset-bluetooth").
    let icon = prop(Prop::DeviceIconName).ends_with("-bluetooth");
    if icon || prop(Prop::DeviceBus) == "bluetooth" || prop(Prop::DeviceApi).starts_with("bluez") || internal.starts_with("bluez") {
        let name = device.unwrap_or_else(|| "Bluetooth".into());
        return PlayingOn { name, kind: DeviceKind::Bluetooth };
    }
    let usb = prop(Prop::DeviceBus) == "usb" || internal.contains(".usb-");
    let place = port.and_then(socket_kind);
    let kind = match place {
        Some(DeviceKind::Hdmi) => DeviceKind::Hdmi,
        _ if usb => DeviceKind::Usb,
        Some(kind) => kind,
        // Without a socket it's software (a null sink, a network one), unless
        // the server says otherwise.
        None if port.is_some() => DeviceKind::BuiltInOther,
        None => DeviceKind::Virtual,
    };
    let socket = port.filter(|_| !usb && place.is_some()).map(socket_name);
    let name = socket.or_else(|| device.map(|d| without_profile(&d, &prop(Prop::DeviceProfileDescription)))).unwrap_or_else(|| internal.into_owned());
    PlayingOn { name, kind }
}

/// What a socket is for, when it says. `None`: "Analog Output" and the like.
fn socket_kind(port: &PortInfo) -> Option<DeviceKind> {
    match port.port_type {
        PortType::Speaker | PortType::Earpiece | PortType::Handset => return Some(DeviceKind::BuiltInSpeakers),
        PortType::Headphones | PortType::Headset => return Some(DeviceKind::BuiltInHeadphones),
        PortType::Hdmi | PortType::Tv => return Some(DeviceKind::Hdmi),
        _ => {}
    }
    // Servers before 14 don't send the type.
    let words = format!("{} {}", port.name.to_string_lossy(), port.description.as_ref().map(|d| d.to_string_lossy()).unwrap_or_default()).to_lowercase();
    let says = |w: &str| words.contains(w);
    if says("headphone") || says("headset") {
        Some(DeviceKind::BuiltInHeadphones)
    } else if says("speaker") || says("earpiece") {
        Some(DeviceKind::BuiltInSpeakers)
    } else if says("hdmi") || says("displayport") {
        Some(DeviceKind::Hdmi)
    } else {
        None
    }
}

/// The socket's description, less the "playback" phones' profiles put after it.
fn socket_name(port: &PortInfo) -> String {
    let said = port.description.as_ref().unwrap_or(&port.name).to_string_lossy();
    let said = said.trim();
    for tail in [" playback", " output"] {
        if let Some(at) = said.len().checked_sub(tail.len()).filter(|at| *at > 0)
            && said.get(at..).is_some_and(|end| end.eq_ignore_ascii_case(tail))
        {
            return said[..at].trim_end().to_owned();
        }
    }
    said.to_owned()
}

fn without_profile(device: &str, profile: &str) -> String {
    let short = device.strip_suffix(profile).map(str::trim_end).filter(|s| !s.is_empty());
    short.unwrap_or(device).to_owned()
}

/// Where libpulse looks for the server, in its order. `PULSE_SERVER` can name
/// several; one on another machine is left out, and looked for no further.
fn socket_paths() -> Vec<PathBuf> {
    let var = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    if let Some(servers) = var("PULSE_SERVER") {
        return servers.split_whitespace().filter_map(local_socket).collect();
    }
    let runtime = var("PULSE_RUNTIME_PATH").map(PathBuf::from).or_else(|| Some(PathBuf::from(var("XDG_RUNTIME_DIR")?).join("pulse")));
    runtime.into_iter().map(|dir| dir.join("native")).collect()
}

/// The server restarted after this app's sandbox was set up, so every
/// connection is refused until the app starts again. Flatpak mounts the
/// server's socket file, not its folder (where it keeps a link), and a
/// restarted server makes a new file: the sandbox keeps the old one, and its
/// mount table says the file it mounted is gone.
pub(crate) fn left_behind() -> bool {
    let Ok(table) = std::fs::read_to_string("/proc/self/mountinfo") else { return false };
    socket_paths().iter().any(|path| mounted_and_gone(&table, path))
}

/// Whether `table` (a `/proc/self/mountinfo`) mounts at `path` a file that
/// has since been deleted.
fn mounted_and_gone(table: &str, path: &Path) -> bool {
    let Some(path) = path.to_str() else { return false };
    table.lines().any(|line| {
        let mut fields = line.split(' ').skip(3);
        let (root, at) = (fields.next(), fields.next());
        at == Some(path) && root.is_some_and(|root| root.ends_with("//deleted"))
    })
}

/// `unix:/run/…` or `/run/…`, with or without `{machine id}` in front.
fn local_socket(server: &str) -> Option<PathBuf> {
    let server = server.strip_prefix('{').map_or(server, |s| s.split_once('}').map_or(s, |(_, s)| s));
    let path = server.strip_prefix("unix:").unwrap_or(server);
    path.starts_with('/').then(|| path.into())
}

/// Where libpulse keeps the secret it shows the server.
fn cookie_path() -> Option<PathBuf> {
    std::env::var_os("PULSE_COOKIE").map(PathBuf::from).or_else(|| {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        [home.join(".config/pulse/cookie"), home.join(".pulse-cookie")].into_iter().find(|p| p.exists())
    })
}

/// The cookie at `path`, or zeros, as libpulse sends when there's none to
/// read: a Flatpak can't see it. Zeros are only wrong, and a local client
/// doesn't need it right; an empty cookie is a protocol error.
fn cookie(path: Option<&Path>) -> Vec<u8> {
    path.and_then(|p| std::fs::read(p).ok()).filter(|c| c.len() == COOKIE).unwrap_or_else(|| vec![0; COOKIE])
}

#[cfg(test)]
mod tests;

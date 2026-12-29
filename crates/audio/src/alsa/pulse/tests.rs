use super::*;
use pulseaudio::protocol::port_info::{PortAvailable, PortDirection};
use pulseaudio::protocol::{SubscriptionEvent, SubscriptionEventFacility, SubscriptionEventType};
use pulseaudio::protocol::{read_command_message, write_ack_message, write_reply_message};
use std::ffi::CString;
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use testkit::wait_until;

/// What the fake server has, changed by the test.
#[derive(Default)]
struct House {
    sinks: Vec<SinkInfo>,
    streams: Vec<SinkInputInfo>,
    default: Option<CString>,
}

/// A PulseAudio server that answers what [`Server`] asks, over a real socket.
struct FakeServer {
    house: Arc<Mutex<House>>,
    clients: Arc<Mutex<Vec<UnixStream>>>,
    /// Times the sinks were asked for: how often the watcher looked.
    looks: Arc<AtomicUsize>,
    path: PathBuf,
}

impl FakeServer {
    fn start(path: PathBuf, house: House) -> Self {
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = Self { house: Arc::new(Mutex::new(house)), clients: Arc::default(), looks: Arc::default(), path };
        let (house, clients, looks) = (server.house.clone(), server.clients.clone(), server.looks.clone());
        thread::spawn(move || {
            for client in listener.incoming() {
                let client = client.unwrap();
                // A dropped server refuses the next client.
                if Arc::strong_count(&clients) == 1 {
                    return;
                }
                clients.lock().unwrap().push(client.try_clone().unwrap());
                let (house, looks) = (house.clone(), looks.clone());
                thread::spawn(move || serve(client, &house, &looks));
            }
        });
        server
    }

    /// Changes the house and tells the clients that something `facility` did.
    fn change(&self, facility: SubscriptionEventFacility, f: impl FnOnce(&mut House)) {
        f(&mut self.house.lock().unwrap());
        let event = SubscriptionEvent { event_facility: facility, event_type: SubscriptionEventType::Changed, index: Some(0) };
        for client in self.clients.lock().unwrap().iter_mut() {
            let _ = write_command_message(client, u32::MAX, &Command::SubscribeEvent(event), MAX_VERSION);
        }
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        for client in std::mem::take(&mut *self.clients.lock().unwrap()) {
            let _ = client.shutdown(std::net::Shutdown::Both);
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

fn serve(client: UnixStream, house: &Mutex<House>, looks: &AtomicUsize) {
    let mut client = BufReader::new(client);
    let v = MAX_VERSION;
    while let Ok((tag, command)) = read_command_message(&mut client, v) {
        let out = client.get_mut();
        let house = house.lock().unwrap();
        match command {
            // As the real one does: another length is a protocol error.
            Command::Auth(auth) if auth.cookie.len() != COOKIE => return drop(out.shutdown(std::net::Shutdown::Both)),
            Command::Auth(_) => write_reply_message(out, tag, &AuthReply { version: v, use_memfd: false, use_shm: false }, v),
            Command::SetClientName(_) => write_reply_message(out, tag, &SetClientNameReply { client_id: 1 }, v),
            Command::Subscribe(_) => write_ack_message(out, tag),
            Command::GetServerInfo => write_reply_message(out, tag, &ServerInfo { default_sink_name: house.default.clone(), ..ServerInfo::default() }, v),
            Command::GetSinkInputInfoList => write_reply_message(out, tag, &house.streams, v),
            Command::GetSinkInfoList => {
                looks.fetch_add(1, Ordering::Relaxed);
                write_reply_message(out, tag, &house.sinks, v)
            }
            other => panic!("asked {other:?}"),
        }
        .unwrap();
    }
}

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

fn port(name: &str, description: &str, port_type: PortType) -> PortInfo {
    PortInfo {
        name: c(name),
        port_type,
        description: Some(c(description)),
        dir: PortDirection::Input,
        priority: 100,
        available: PortAvailable::Unknown,
        availability_group: None,
    }
}

fn sink(index: u32, name: &str, description: &str, props: &[(Prop, &str)], ports: Vec<PortInfo>) -> SinkInfo {
    let mut all = Props::new();
    for (prop, value) in props {
        all.set(*prop, c(value));
    }
    SinkInfo { name: c(name), description: Some(c(description)), props: all, ports, ..SinkInfo::new_dummy(index) }
}

/// The OnePlus 6T's two, as its UCM profile names them.
fn speaker() -> SinkInfo {
    let name = "alsa_output.platform-sound.HiFi__Speaker__sink";
    sink(0, name, "Built-in Audio Speaker playback", &[], vec![port("[Out] Speaker", "Speaker playback", PortType::Speaker)])
}

fn headphones() -> SinkInfo {
    let name = "alsa_output.platform-sound.HiFi__Headphones__sink";
    sink(1, name, "Built-in Audio Headphones playback", &[], vec![port("[Out] Headphones", "Headphones playback", PortType::Headphones)])
}

fn earbuds() -> SinkInfo {
    let props = [(Prop::DeviceBus, "bluetooth"), (Prop::DeviceApi, "bluez")];
    sink(7, "bluez_sink.AC_BF_71_00_00_00.a2dp_sink", "Technics EAH-AZ100", &props, vec![port("headset-output", "Headset", PortType::Headset)])
}

fn stream(index: u32, sink: u32, pid: &str, program: &str) -> SinkInputInfo {
    let mut props = Props::new();
    props.set(Prop::ApplicationProcessId, c(pid));
    props.set(Prop::ApplicationProcessBinary, c(program));
    let like = SinkInfo::new_dummy(0);
    SinkInputInfo {
        index,
        name: c("ALSA Playback"),
        sink_index: sink,
        props,
        sample_spec: like.sample_spec,
        channel_map: like.channel_map,
        cvolume: like.cvolume,
        format: like.formats[0].clone(),
        ..SinkInputInfo::default()
    }
}

/// This process's stream, as libpulse would describe it.
fn ours(index: u32, sink: u32) -> SinkInputInfo {
    let me = Me::this_process();
    stream(index, sink, &me.pid, me.program.as_deref().unwrap())
}

fn house() -> House {
    let sinks = vec![speaker(), headphones()];
    House { default: Some(sinks[0].name.clone()), sinks, streams: Vec::new() }
}

fn says(watcher: &Watcher, name: &str) -> bool {
    watcher.playing_on().is_some_and(|on| on.name == name)
}

fn named(sink: &SinkInfo) -> (String, DeviceKind) {
    let PlayingOn { name, kind } = describe(sink);
    (name, kind)
}

#[test]
fn it_names_the_default_output_then_follows_our_stream_wherever_its_moved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native");
    let server = FakeServer::start(path.clone(), house());
    let watcher = Watcher::on(move || vec![path.clone()]);
    wait_until("the default output's name", || says(&watcher, "Speaker"));
    assert_eq!(watcher.stream_on(), None, "where a stream would go, with none there");

    // Someone else's stream on another output is none of ours.
    server.change(SubscriptionEventFacility::SinkInput, |h| h.streams = vec![stream(3, 1, "2", "rede"), ours(4, 0)]);
    let looks = server.looks.load(Ordering::Relaxed);
    wait_until("another look", || server.looks.load(Ordering::Relaxed) > looks);
    assert!(says(&watcher, "Speaker"));
    wait_until("our stream to be found", || watcher.stream_on().is_some_and(|on| on.name == "Speaker"));

    // Earbuds connect, and the server moves our stream to them.
    let moved = Instant::now();
    server.change(SubscriptionEventFacility::SinkInput, |h| {
        h.sinks.push(earbuds());
        h.streams[1].sink_index = 7;
    });
    wait_until("the earbuds' name", || says(&watcher, "Technics EAH-AZ100"));
    assert!(moved.elapsed() < testkit::slack(Duration::from_secs(1)), "within about a second");

    // The default moving elsewhere doesn't matter while the stream stays.
    server.change(SubscriptionEventFacility::Server, |h| h.default = Some(headphones().name));
    let looks = server.looks.load(Ordering::Relaxed);
    wait_until("another look", || server.looks.load(Ordering::Relaxed) > looks);
    assert!(says(&watcher, "Technics EAH-AZ100"));
    // The stream closed: it's where the next would go.
    server.change(SubscriptionEventFacility::SinkInput, |h| h.streams.clear());
    wait_until("the new default's name", || says(&watcher, "Headphones"));
    assert_eq!(watcher.stream_on(), None);
}

#[test]
fn nothing_is_asked_while_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native");
    let server = FakeServer::start(path.clone(), house());
    let watcher = Watcher::on(move || vec![path.clone()]);
    wait_until("the name", || says(&watcher, "Speaker"));
    let looks = server.looks.load(Ordering::Relaxed);
    thread::sleep(Duration::from_millis(400));
    assert_eq!(server.looks.load(Ordering::Relaxed), looks);
    // A bunch of changes is one look, or a few: not one each.
    for _ in 0..100 {
        server.change(SubscriptionEventFacility::Sink, |_| ());
    }
    wait_until("a look after the changes", || server.looks.load(Ordering::Relaxed) > looks);
    thread::sleep(3 * BUNCH);
    assert!(server.looks.load(Ordering::Relaxed) - looks < 20);
}

#[test]
fn a_cookie_out_of_reach_or_cut_short_is_sent_as_zeros() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cookie");
    assert_eq!(cookie(None), [0; COOKIE]);
    assert_eq!(cookie(Some(&path)), [0; COOKIE], "a Flatpak can't see the user's");
    std::fs::write(&path, [7; 12]).unwrap();
    assert_eq!(cookie(Some(&path)), [0; COOKIE]);
    std::fs::write(&path, [7; COOKIE]).unwrap();
    assert_eq!(cookie(Some(&path)), [7; COOKIE]);
}

#[test]
fn a_server_that_goes_is_forgotten_and_found_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native");
    let server = FakeServer::start(path.clone(), house());
    let theirs = path.clone();
    let watcher = Watcher::on(move || vec![theirs.clone()]);
    wait_until("the name", || says(&watcher, "Speaker"));
    drop(server);
    wait_until("the name to go", || watcher.playing_on().is_none());
    let mut back = house();
    back.default = Some(headphones().name);
    let _server = FakeServer::start(path, back);
    wait_until("the new server's name", || says(&watcher, "Headphones"));
}

#[test]
fn without_a_server_it_costs_nothing_and_opening_a_stream_looks_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native");
    let tries = Arc::new(AtomicUsize::new(0));
    let (theirs, counted) = (path.clone(), tries.clone());
    let began = Instant::now();
    let watcher = Watcher::on(move || {
        counted.fetch_add(1, Ordering::Relaxed);
        vec![theirs.clone()]
    });
    assert!(began.elapsed() < testkit::slack(Duration::from_millis(100)), "the start doesn't wait for it");
    assert_eq!(watcher.playing_on(), None);
    wait_until("a few tries", || tries.load(Ordering::Relaxed) >= 4);
    // The next is two seconds off by now.
    let _server = FakeServer::start(path, house());
    let asked = Instant::now();
    wait_until("the name", || {
        watcher.look_again();
        says(&watcher, "Speaker")
    });
    assert!(asked.elapsed() < testkit::slack(Duration::from_secs(1)));
    drop(watcher);
}

#[test]
fn it_ends_at_once_while_it_waits_for_the_server_or_for_a_silent_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native");
    let server = FakeServer::start(path.clone(), house());
    let theirs = path.clone();
    let watcher = Watcher::on(move || vec![theirs.clone()]);
    wait_until("the name", || says(&watcher, "Speaker"));
    let ends = |watcher: Watcher| {
        let ended = watcher.ended.clone();
        drop(watcher);
        ended.recv_timeout(Duration::ZERO) == Err(crossbeam_channel::RecvTimeoutError::Disconnected)
    };
    assert!(ends(watcher), "asleep, waiting for a change");
    drop(server);

    // One that takes connections and never answers.
    let deaf = UnixListener::bind(&path).unwrap();
    let watcher = Watcher::on(move || vec![path.clone()]);
    let _conn = deaf.accept().unwrap();
    assert!(ends(watcher), "waiting for an answer");
}

#[test]
fn outputs_are_named_as_their_user_would() {
    use DeviceKind as K;
    assert_eq!(named(&speaker()), ("Speaker".into(), K::BuiltInSpeakers));
    assert_eq!(named(&headphones()), ("Headphones".into(), K::BuiltInHeadphones));
    assert_eq!(named(&earbuds()), ("Technics EAH-AZ100".into(), K::Bluetooth));
    // As a OnePlus 6T's sound chip offers them.
    let offloaded = |icon| sink(5, "wilson_bluetooth", "Technics EAH-AZ100 (DSP)", &[(Prop::DeviceApi, "alsa"), (Prop::DeviceIconName, icon)], vec![]);
    assert_eq!(named(&offloaded("audio-headset-bluetooth")), ("Technics EAH-AZ100 (DSP)".into(), K::Bluetooth));
    assert_eq!(named(&offloaded("audio-card")).1, K::Virtual);

    let laptop = |active_port, ports| SinkInfo {
        active_port,
        ..sink(
            0,
            "alsa_output.pci-0000_00_1f.3.analog-stereo",
            "Built-in Audio Analog Stereo",
            &[(Prop::DeviceBus, "pci"), (Prop::DeviceProfileDescription, "Analog Stereo")],
            ports,
        )
    };
    let jacks = vec![port("analog-output-speaker", "Speakers", PortType::Speaker), port("analog-output-headphones", "Headphones", PortType::Headphones)];
    assert_eq!(named(&laptop(0, jacks.clone())), ("Speakers".into(), K::BuiltInSpeakers));
    assert_eq!(named(&laptop(1, jacks)), ("Headphones".into(), K::BuiltInHeadphones), "the socket in use, not the first");
    // "Analog Output" says less than the device does.
    assert_eq!(named(&laptop(0, vec![port("analog-output", "Analog Output", PortType::Analog)])), ("Built-in Audio".into(), K::BuiltInOther));
    // An old server sends no type.
    assert_eq!(named(&laptop(0, vec![port("hdmi-output-0", "HDMI / DisplayPort", PortType::Unknown)])), ("HDMI / DisplayPort".into(), K::Hdmi));

    let props = [(Prop::DeviceBus, "usb"), (Prop::DeviceProfileDescription, "Analog Stereo")];
    let dac =
        sink(2, "alsa_output.usb-Topping_E30-00.analog-stereo", "E30 Analog Stereo", &props, vec![port("analog-output", "Analog Output", PortType::Analog)]);
    assert_eq!(named(&dac), ("E30".into(), K::Usb));
    let headset = sink(2, "alsa_output.usb-Jabra-00.analog-stereo", "Jabra Evolve Analog Stereo", &props, vec![port("x", "Headphones", PortType::Headphones)]);
    assert_eq!(named(&headset), ("Jabra Evolve".into(), K::Usb), "a USB headset by its own name");
    assert_eq!(named(&sink(3, "combined", "Simultaneous output", &[], vec![])), ("Simultaneous output".into(), K::Virtual));
    assert_eq!(named(&SinkInfo { description: None, ..sink(3, "null", "", &[], vec![]) }), ("null".into(), K::Virtual));
}

#[test]
fn our_stream_is_told_from_another_flatpaks_with_the_same_process_id() {
    let me = Me { pid: "2".into(), program: Some("ond".into()) };
    let streams = [stream(1, 0, "2", "rede"), stream(2, 1, "2", "ond"), stream(3, 0, "77", "ond")];
    assert_eq!(our_stream(&streams, &me).map(|s| s.index), Some(2));
    // Replaced on disk by an update while it runs.
    assert!(me.owns(&stream(1, 0, "2", "ond (deleted)").props));
    // While one stream gives way to the next: the one that plays.
    let mut two = [stream(8, 0, "2", "ond"), stream(9, 1, "2", "ond")];
    assert_eq!(our_stream(&two, &me).map(|s| s.index), Some(9));
    two[1].corked = true;
    assert_eq!(our_stream(&two, &me).map(|s| s.index), Some(8));
}

#[test]
fn a_socket_the_server_has_replaced_since_the_sandbox_began_is_out_of_reach() {
    // As a Flatpak sandbox's table reads before and after PulseAudio restarts.
    let live = "1167 1085 0:66 /pulse/native /run/flatpak/pulse/native ro,nosuid,nodev,relatime master:468 - tmpfs tmpfs rw,mode=700";
    let gone = "1167 1085 0:66 /pulse/native//deleted /run/flatpak/pulse/native ro,nosuid,nodev,relatime master:468 - tmpfs tmpfs rw,mode=700";
    let other = "1166 1085 0:102 /bindfileIEfjfb//deleted /run/flatpak/pulse/config ro,nosuid,nodev,relatime - tmpfs tmpfs rw";
    let socket = Path::new("/run/flatpak/pulse/native");
    assert!(!mounted_and_gone(&format!("{other}\n{live}"), socket));
    assert!(mounted_and_gone(&format!("{other}\n{gone}"), socket));
    assert!(!mounted_and_gone(gone, Path::new("/run/user/1000/pulse/native")), "outside a sandbox nothing is mounted there");
}

#[test]
fn only_a_server_on_this_machine_is_looked_for() {
    let path = |s: &str| local_socket(s).map(|p| p.to_string_lossy().into_owned());
    assert_eq!(path("unix:/run/flatpak/pulse/native").as_deref(), Some("/run/flatpak/pulse/native"));
    assert_eq!(path("{0123abc}unix:/run/user/1000/pulse/native").as_deref(), Some("/run/user/1000/pulse/native"));
    assert_eq!(path("/tmp/native").as_deref(), Some("/tmp/native"));
    assert_eq!(path("tcp:nas.local:4713"), None);
    assert_eq!(path("nas.local"), None);
}

/// The whole way, on a real server: needs `pulseaudio`, `pactl` and ALSA's
/// `default` going to its plugin. It starts and kills a server of its own,
/// so give it a runtime directory of its own too (the command is in TESTING.md).
#[test]
#[ignore = "needs PulseAudio; starts and kills a server in XDG_RUNTIME_DIR"]
fn playing_through_a_real_server_that_moves_us_and_restarts() {
    use crate::{Command as Do, EngineConfig, Event, PlayState, TrackSource, default_backend, spawn};
    let run = |cmd: &str, args: &[&str]| {
        let out = std::process::Command::new(cmd).args(args).env_remove("PULSE_SERVER").output().unwrap_or_else(|e| panic!("{cmd}: {e}"));
        assert!(out.status.success(), "{cmd} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(std::env::var("PULSE_SERVER").is_err(), "not on somebody's server");
    let dir = tempfile::tempdir().unwrap();
    // The server's names for its Bluetooth outputs start with "bluez".
    let null = |sink: &str, name: &str| format!("module-null-sink sink_name={sink} sink_properties=device.description={name}");
    let start = || {
        let (speaker, earbuds) = (null("Phone", "Phone"), null("bluez_sink.Earbuds", "Earbuds"));
        let args = ["-n", "--daemonize=yes", "--exit-idle-time=-1", "-L", "module-native-protocol-unix", "-L", &speaker, "-L", &earbuds];
        run("pulseaudio", &args);
        run("pactl", &["set-default-sink", "Phone"]);
    };
    start();
    let rate = 44_100u32;
    let song = dir.path().join("song.wav");
    std::fs::write(&song, quiet_tone(rate, 120)).unwrap();
    let engine = spawn(EngineConfig::default(), default_backend(), None);
    let mut on = None;
    let mut wait_for = |what: &str, done: &dyn Fn(&Event) -> bool| {
        let deadline = testkit::Deadline::within(Duration::from_secs(20));
        let asked = Instant::now();
        loop {
            let event = engine.events.recv_timeout(deadline.left()).unwrap_or_else(|_| panic!("waiting for {what}"));
            println!("  {event:?}");
            assert!(!matches!(event, Event::Error { .. } | Event::Ended { .. }), "waiting for {what}: {event:?}");
            if let Event::PlayingOn(now) = &event {
                on.clone_from(now);
            }
            if done(&event) {
                return asked.elapsed();
            }
        }
    };
    let plays_on = |name: &'static str| move |e: &Event| matches!(e, Event::PlayingOn(Some(on)) if on.name == name);
    wait_for("the default output, nothing playing", &plays_on("Phone"));
    engine.send(Do::Play(TrackSource { id: "a".into(), url: format!("file://{}", song.display()), suffix: Some("wav".into()), ..Default::default() }));
    wait_for("the song", &|e| matches!(e, Event::TrackStarted { .. }));
    let position = || engine.status.source_position_secs();
    wait_until("it to play", || position() > 1.0);

    let stream = || run("pactl", &["list", "short", "sink-inputs"]).split_whitespace().next().expect("our stream at the server").to_owned();
    // The most the server has waiting for it, over a second: its buffer's size, nearly.
    let queued_ms = || {
        let mut most = 0;
        for _ in 0..40 {
            let list = run("pactl", &["list", "sink-inputs"]);
            let usec = list.lines().find_map(|l| l.trim().strip_prefix("Buffer Latency: ")?.strip_suffix(" usec")?.parse::<u64>().ok());
            most = most.max(usec.expect("our stream's latency") / 1000);
            thread::sleep(Duration::from_millis(25));
        }
        most
    };
    let before = queued_ms();
    // As when earbuds connect: the default goes there, and we with it.
    run("pactl", &["set-default-sink", "bluez_sink.Earbuds"]);
    run("pactl", &["move-sink-input", &stream(), "bluez_sink.Earbuds"]);
    let took = wait_for("the output it was moved to", &plays_on("Earbuds"));
    println!("followed the move in {took:?}");
    assert!(took < Duration::from_secs(1));
    let at = position();
    wait_for("a stream with the room Bluetooth needs", &|e| matches!(e, Event::TrackStarted { restart: true, .. }));
    wait_until("it to play on", || position() > at + 1.0);
    let after = queued_ms();
    println!("{before} ms queued at most before, {after} on Bluetooth");
    assert!(after > before && (220..=400).contains(&after), "{before} ms, then {after}");
    // Mid-song, the engine and the decoder leave the CPU asleep between bursts.
    let playing = wakeups(Duration::from_secs(3));
    println!("wakeups a second while playing: {playing:?}");
    engine.send(Do::Pause);
    wait_until("it to pause", || engine.status.state() == PlayState::Paused);
    // Paused a while, it stops asking for audio: the server corks the
    // stream, and may let its output sleep. Nothing of ours runs meanwhile.
    let corked = || run("pactl", &["list", "sink-inputs"]).lines().any(|l| l.trim() == "Corked: yes");
    wait_until("the paused stream to be corked", corked);
    let cpu = cpu_ticks();
    let paused = wakeups(Duration::from_secs(2));
    println!("{} ticks of CPU in 2 s paused; wakeups a second: {paused:?}", cpu_ticks() - cpu);
    assert!(cpu_ticks() - cpu < 10, "a suspended stream costs nothing");
    for (name, most) in [("audio-engine", 15.0), ("audio-decode", 15.0)] {
        assert!(playing[name] < most && paused[name] < most, "{name}: {} a second playing, {} paused", playing[name], paused[name]);
    }
    run("pactl", &["set-default-sink", "Phone"]);
    run("pactl", &["move-sink-input", &stream(), "Phone"]);
    wait_for("the output while paused", &plays_on("Phone"));
    // Off Bluetooth again it gets a smaller buffer, once, and stays paused.
    wait_for("a stream without the room Bluetooth needs", &|e| matches!(e, Event::TrackStarted { restart: true, .. }));
    assert_eq!(engine.status.state(), PlayState::Paused);
    let at = position();
    engine.send(Do::Resume);
    wait_until("it to play on from where it was", || !corked() && position() > at + 0.5);
    assert!(position() - at < 3.0, "from {at}, not {}", position());
    let after = queued_ms();
    println!("{after} ms queued at most off Bluetooth again");
    assert!(after < 220, "{after} ms");
    let restarts = engine.events.try_iter().filter(|e| matches!(e, Event::TrackStarted { .. })).count();
    assert_eq!(restarts, 0, "one new stream was enough");

    // The server dies under it, and is away for a second and a half.
    let before = position();
    run("pkill", &["-9", "-x", "pulseaudio"]);
    let cpu = cpu_ticks();
    wait_for("the name to go", &|e| matches!(e, Event::PlayingOn(None)));
    wait_until("the loss to be noticed", || engine.status.state() == PlayState::Loading);
    thread::sleep(Duration::from_millis(1500));
    // A container without an init leaves the dead server a zombie, which the
    // next would take for one still running.
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    let _ = std::fs::remove_file(runtime.join("pulse/pid"));
    println!("{} ticks of CPU while it was away", cpu_ticks() - cpu);
    assert!(cpu_ticks() - cpu < 60, "no thread spins meanwhile");
    start();
    wait_for("the song to start again", &|e| matches!(e, Event::TrackStarted { restart: true, .. }));
    wait_for("the name", &plays_on("Phone"));
    let at = position();
    wait_until("it to play on", || position() > at + 1.0);
    assert!(at >= before - 0.5 && at < before + 3.0, "from {before}, not {at}");

    // Now it's away past every try: the song waits, paused where it was,
    // with the output to blame, and plays on when asked once the server's back.
    let before = position();
    run("pkill", &["-9", "-x", "pulseaudio"]);
    let deadline = testkit::Deadline::within(Duration::from_secs(60));
    let (kind, why) = loop {
        match engine.events.recv_timeout(deadline.left()).expect("the engine gives up on the output") {
            Event::Error { kind, message, .. } => break (kind, message),
            event => assert!(!matches!(event, Event::Ended { .. }), "{event:?}"),
        }
    };
    println!("gave up: {why}");
    assert_eq!(kind, crate::ErrorKind::Output);
    assert_eq!(engine.status.state(), PlayState::Paused);
    let _ = std::fs::remove_file(runtime.join("pulse/pid"));
    start();
    engine.send(Do::Resume);
    let deadline = testkit::Deadline::within(Duration::from_secs(20));
    while !matches!(engine.events.recv_timeout(deadline.left()).expect("the song to start again"), Event::TrackStarted { restart: true, .. }) {}
    let at = position();
    wait_until("it to play on", || position() > at + 1.0);
    assert!(at >= before - 0.5 && at < before + 3.0, "from {before}, not {at}");
    let began = Instant::now();
    engine.shutdown(Duration::from_secs(2));
    assert!(began.elapsed() < Duration::from_secs(1));
    let _ = std::process::Command::new("pkill").args(["-x", "pulseaudio"]).status();
}

/// How often each of our threads woke in a second, over `span`.
fn wakeups(span: Duration) -> std::collections::BTreeMap<String, f64> {
    let count = || {
        let mut all = std::collections::BTreeMap::<String, u64>::new();
        for task in std::fs::read_dir("/proc/self/task").unwrap().flatten() {
            let Ok(status) = std::fs::read_to_string(task.path().join("status")) else { continue };
            let field = |name: &str| status.lines().find_map(|l| l.strip_prefix(name)).map(str::trim);
            if let (Some(name), Some(n)) = (field("Name:"), field("voluntary_ctxt_switches:")) {
                *all.entry(name.to_owned()).or_default() += n.parse::<u64>().unwrap();
            }
        }
        all
    };
    let before = count();
    thread::sleep(span);
    count().into_iter().map(|(name, n)| (name.clone(), n.saturating_sub(before.get(&name).copied().unwrap_or(0)) as f64 / span.as_secs_f64())).collect()
}

fn cpu_ticks() -> u64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    stat.rsplit(") ").next().unwrap().split(' ').skip(11).take(2).map(|n| n.parse::<u64>().unwrap()).sum()
}

fn quiet_tone(rate: u32, secs: u32) -> Vec<u8> {
    let data: Vec<u8> = (0..rate * secs).flat_map(|i| (((i as f32 * 0.05).sin() * 900.0) as i16).to_le_bytes().repeat(2)).collect();
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    for n in [1u16, 2] {
        wav.extend(n.to_le_bytes());
    }
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 4).to_le_bytes());
    for n in [4u16, 16] {
        wav.extend(n.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    wav
}

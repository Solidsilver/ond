# Manual test checklist

What automated tests can't cover: real hardware, the real server, and macOS integration.
Run with `cargo run -p ond-player --release`. Visual review without a server:
`cargo test -p ond-player --release snapshots -- --ignored --nocapture` → `target/snapshots/*.png`.
Frame times on a big library and the search index's keystroke latency:
`cargo test -p ond-player --release perf -- --ignored --nocapture`.

## Audio output
- [ ] UMC22, 16/44.1 file, bit-perfect: green dot; Audio MIDI Setup shows 44.1 kHz; other apps are silent on the UMC22 (hog mode).
- [ ] UMC22, 24/96 file: plays; status reads `24/96 → 16/48 · resampled, dithered · device limit`; no clicks at track changes.
- [ ] Headphone jack, 24/96 file: verified at 96 kHz; 24/192 plays at 96 kHz (resampled).
- [ ] Speakers: Normal by default; bit-perfect shows "not verified (macOS speaker processing)".
- [ ] Toggle Normal ↔ bit-perfect mid-track (⇧⌘B): no restart. Back in Normal, other apps can play again.
- [ ] Stop playback in bit-perfect: other apps can use the DAC again (hog released). Same after quitting.
- [ ] Unplug the UMC22 mid-track: continues on speakers; "Switch back" appears when it's plugged back in.
- [ ] Per-device mode remembered across devices and restarts.
- [ ] Output panel: System output follows the system default (no device list, every device plays Normal); Choose a device goes back to the device last chosen; picking one in the list leaves System output. Settings › Output shows the same choice.
- [ ] UMC22 in bit-perfect: the toolbar slider sets the device's own level (a green dot in its knob; the dB beside it as Settings › Output has it), the panel's row has the exact dB (↑↓ 0.5 dB, ⇧ 0.1, scrolling) and mute. Dragging it doesn't jump back after letting go; a change made in Audio MIDI Setup (or `alsamixer`) shows in Ond within a second; turning it while muted unmutes.
- [ ] Settings › Output: the eye on a device's row takes it out of the output menu and puts it back; a device put in a new group shows under that heading in the menu, between the hardware and Other.
- [ ] Following the system default, plug in headphones mid-track (or pick another default in Control Center): playback moves there and carries on from where it was.
- [ ] UMC22 in bit-perfect, a 44.1 kHz track followed by a 96 kHz one: other apps stay silent across the switch (hog kept through the reopen); no extra click beyond the rate change.
- [ ] Toggle Normal → bit-perfect mid-track with a 24-bit file on a DAC that shares at 16 bits: the status shows the wider format, and a bit-exact check (loopback recording, or the DAC's own bit meter) shows the samples weren't dithered down to 16 bits.
- [ ] A 16-bit track followed by a 24-bit one at the same rate (queue them by hand if no album mixes them), bit-perfect on the headphone jack: no gap or click between them, Audio MIDI Setup shows no reopen, and the status changes from `16/44.1` to `24/44.1` at the boundary. On the UMC22 (16-bit) the 24-bit track reads `dithered` and the 16-bit one doesn't; a loopback recording of the 16-bit one is bit-exact.
- [ ] A 44.1 kHz track followed by a 48 kHz one (a format change): the first track's last note isn't clipped before the switch. Same at the end of the queue: the last track's tail plays out before playback stops.
- [ ] On a Linux phone, with a downloaded album or book playing, run `systemctl --user stop pulseaudio.socket pulseaudio` for half a minute: the app says it couldn't reach the sound output and pauses where it was (Ond doesn't skip the song). Start PulseAudio again and press play: it carries on from there, and the download is still marked downloaded.
- [ ] On a Linux phone, Flatpak build, with a book or album playing: `systemctl --user restart pulseaudio` (or a crash, as when a second Bluetooth device connects). The app says the sound server restarted and asks to be reopened, at once rather than after 20 seconds; reopened, it plays from where it was, downloads untouched.
- [ ] On a Linux phone, with a book or album playing, pause and wait ten seconds: `pactl list sink-inputs` shows the app's stream `Corked: yes`, and `top` shows the app near 0% CPU. Play carries on at once from the same spot. Pause in the middle of a song still downloading (Ond): the download finishes while paused.
- [ ] On a Linux phone with idle suspend on, pause a book in Rede, let the phone sleep for over five minutes, and play: it goes back by the "rewind after a pause" setting.
- [ ] On a Linux phone, start a long song or book that isn't downloaded, turn Wi-Fi off for 20 seconds while it's still loading, and turn it on again: the download finishes, with no error message.
- [ ] On a Linux phone, leave Rede open and paused, let the phone sleep for some minutes, and wake it: no connection error shows while Wi-Fi comes back, and the books aren't faded a few seconds later. With the server really out of reach, "Couldn't reach the server" shows after about 15 seconds and goes by itself once the server is back.
- [ ] On Phosh, with another app open, launch Ond, then Rede, from the app drawer: a splash with the app's icon covers the last app at once and goes as the window appears, not seconds later. With Rede open, sign in through the browser: Rede comes forward with no splash left over it. On GNOME, the busy pointer ends when the window opens.
- [ ] On a Linux phone, pull down from the top of Home, Library, Downloads, Stats and a book in Rede: a disc follows the finger, its ring closes, and letting go syncs. Scrolled down, the same drag only scrolls.
- [ ] The same in Ond on Home, Library, Favorites, Playlists, an album and a playlist: songs added on the server show up. With the server out of reach the pull says "Reconnecting…", and Ond is online again soon after the server is.
- [ ] On a Linux phone with the screen off and music playing, `grep voluntary /proc/$(pidof Ond)/task/*/status` twice, ten seconds apart: `audio-engine` and `audio-decode` each woke under 15 times a second.
- [ ] On a Linux phone, Flatpak build, play something for a minute: the output's name shows in Ond's Player, and `journalctl -b | grep "kicking client"` has nothing new.
- [ ] On a Linux phone, connect Bluetooth earbuds mid-track: playback moves to them and carries on from where it was, then plays half an hour with the screen off without gaps (the log has no new underruns). Pause answers within about a third of a second. At the end of the queue the last track's tail plays out.

On Linux, one test plays through a real PulseAudio: it checks that Ond names the output it's on, follows a move, gets a larger buffer once it's on Bluetooth, carries on after the server is killed and restarted, and, when the server stays away past every retry, pauses where it was until play is pressed with the server back. It starts and kills a server of its own, so run it where no other PulseAudio matters (a container will do) with `pulseaudio`, `pactl`, `pkill`, ALSA's pulse plugin and `pcm.!default { type pulse }` in `/etc/asound.conf`. The cookie is put out of reach, as it is in a Flatpak:

```sh
XDG_RUNTIME_DIR=$(mktemp -d) PULSE_COOKIE=/nowhere cargo test -p audio real_server -- --ignored --nocapture
```

## Playback
- [ ] Debug build (`cargo run -p ond-player`, no `--release`): a 24/96 FLAC plays without dropouts (dependencies are optimised in debug builds).
- [ ] Gapless: a live album plays without gaps (also a hi-res one, resampled on the UMC22).
- [ ] Seek into an undownloaded part: old audio stops at once, spinner, then plays from the new spot.
- [ ] Previous / ⌥⌘← in the last seconds of the queue: lands and plays (no stuck silence).
- [ ] ReplayGain Track/Album/Auto: status shows `RG … track|album`; levels even out; bit-perfect shows "ReplayGain bypassed".
- [ ] Streaming → Always AAC 256 (check Navidrome has the AAC transcoder): `AAC 256 · transcoded`.
- [ ] Settings › Queue: the Apple Music and Spotify presets set the four rows at once and the queue follows them (Play next goes to the top with Apple Music, after the next track with Ond); changing a row turns the preset to Custom; the choice survives a restart.

## Music folders
- [ ] With a folder live, copy an album onto a watched external drive: it appears a few seconds after the copy ends without Rescan. Delete it: it disappears. Unplug and reconnect the drive: Folder missing appears and then clears automatically, with the stored albums kept while absent.
- [ ] Switch scope away from a folder source, then change its files: its watcher still updates it. Remove the source, then change its files: no scan or notification comes from the removed account.
- [ ] On a network share that delivers no file events, add a track while Ond is closed: reopening still finds it. While open, Rescan finds changes even when the share sends no notifications.
- [ ] First run: pick Music folder, Choose folder… opens the system's folder picker (macOS: NSOpenPanel; Linux: the portal; Windows: the common dialog); a big library shows the count climbing, then the library opens and plays with Wi-Fi off.
- [ ] A folder on an external drive: unplug it mid-play. The playing track stops or plays out what's buffered; the next fails with "…isn't there" and is skipped; Rescan shows Folder missing in the footer and Settings › Sources, and the albums stay. Plug it back in and Rescan: the state clears and the tracks play.
- [ ] Start Ond with that drive unplugged: it opens on the stored library with Folder missing, not a sign-in prompt.
- [ ] A folder on a network share (SMB/NFS): scanning works, and a share that drops mid-scan reports the folder missing rather than emptying the library.
- [ ] A folder with files Ond can't read (a corrupt FLAC, a DRM'd .m4p): Settings › Sources says how many were skipped.
- [ ] Sign out of one server while a folder or another server is open: only that server needs sign-in, the other sources stay usable, and its cached library remains. Sign in again and confirm its existing mirror and downloads are reused.
- [ ] Remove… on a folder source: the music files are all still there afterwards.

## Ond: All sources

Use a release build, two real servers (or a server and a folder) and an audio
device. Automated tests cover identity, session cancellation, scope mapping,
artist matching, playlist resolution and removal with fakes.

- [ ] Both servers connect together. Disconnect one and keep playing from the
  other; focus the window and confirm only the unreachable one reconnects.
- [ ] Play a queue alternating server and folder tracks, including a gapless
  boundary. Control Center/media keys show the right metadata and artwork;
  server play counts and scrobbles go to each track's own server.
- [ ] Work Offline disconnects every server while folder playback and folder
  watches keep working. Returning online reconnects the signed-in servers.
- [ ] Change scope and chips during playback and while syncs run. The queue
  keeps playing, search covers the new scope, and album/artist pages retain
  their place when that entity survives. Each source's sync stays independent.
- [ ] Add a folder track to a server playlist, accept Make an Ond playlist,
  and play/export the copy. The server playlist stays unchanged. Rename,
  reorder and remove entries in the copy, then restart and check its order.
- [ ] Download from each server, relaunch offline, and play both accounts'
  downloaded tracks. Remove one source: only its queue entries, downloads,
  mirror and art go; the other account and original music files remain.

## macOS integration
- [ ] Control Center shows title/artwork/progress; scrubbing there seeks.
- [ ] F7/F8/F9 and headphone buttons work, also with the window minimized.
- [ ] Menu bar: all menus present; checkmarks follow queue/bit-perfect/appearance; ⌘C/⌘V still work in the search field.
- [ ] Mini (⇧⌘M): on top, draggable; "Up next" grows into Compact; geometry restored per mode after relaunch.

## Zoom (Ond and Rede)
Snapshots draw each zoom offscreen; they can't move a real window. Check in both apps:
- [ ] ⌘+ / ⌘= / ⌘− / ⌘0 step 80 → 200% one step a press (no extra tenth from egui), with one "Zoom N%" toast that replaces the last and fades. Ond: View › Zoom In / Zoom Out / Actual Size do the same.
- [ ] Quit at 150% and relaunch: the first frame is already at 150% (no flash at 100%), and the window has its saved size.
- [ ] At 200% the traffic lights sit centred in the title bar (Full and Player) and nothing is drawn under them; at 80% the transport doesn't slide under them either.
- [ ] Full window: zooming in leaves its size alone unless it's under the new minimum, when it grows; shrinking it by hand stops at the minimum for that zoom. On a 1440×900 or 13" screen at 175–200% it stops at 90% of the screen instead (below the content's minimum; Ond's folded sidebar rail crowds at 200% there).
- [ ] Player and Mini at 200%: switch to each (⌥⌘2, ⌥⌘3) and back. Each opens at least at its minimum for that zoom, Mini stays square, nothing is clipped, and Full comes back at its saved size. Zoom from 100% to 200% while in Mini: the window grows to fit, still square.
- [ ] Ond: a managed `zoom` in managed.json locks the stepper ("Set in your Nix config") and the keys do nothing.
- [ ] Linux (our own window buttons): at 150% the buttons and resize edges still work.

## Linux
Try at least one GNOME and one KDE Plasma session, Wayland and X11 if you can.
- [ ] Installs with `./install.sh`; Ond appears in the app grid with its icon, and the running window gets the same icon in the dock/taskbar (app id `dev.solidsilver.ond`).
- [ ] Playback goes through PipeWire in Normal mode: `pw-top` lists Ond while playing. The output picker lists the ALSA sound cards; bit-perfect takes the card from PipeWire and gives it back a few seconds after playback stops (`pw-top` shows the sink go and come back). Unplugging the active device falls back cleanly.
- [ ] Media controls: GNOME's top-bar player / KDE's media widget show title, artist, album and cover; play/pause, next, previous and the seek bar work. Clicking the player should bring Ond forward; on Wayland the compositor may only flag it as wanting attention (it won't hand over focus without an activation token), which is fine. Media keys work. `playerctl metadata` shows the track. The backend now lives in `shell::now_playing`: check it still behaves as before.
- [ ] Ctrl+Alt+←/→ (skip 10 s): GNOME uses these to switch workspaces by default, so they may never reach Ond there. Note whether they do.
- [ ] KDE Connect or GSConnect controls playback from a phone.
- [ ] The password survives a relaunch (GNOME Keyring / KWallet).
- [ ] UI font is the desktop's sans-serif; Japanese titles render.
- [ ] Shortcut overlay (Ctrl+/) shows Ctrl/Alt/Shift names; Ctrl+K, Ctrl+1..6, Ctrl+V into the login fields work.
- [ ] Mini mode: undecorated window can be dragged, resized and closed (Alt+F4); on Wayland check resizing in particular.
- [ ] Settings → Offline → Move opens the desktop's folder dialog; "Show in File Manager" opens the folder.

## Ond on a Linux phone

- [ ] On Phosh, open Ond: it fills the screen at its own scale, with tabs along the foot and no close button. With a saved Player or Mini window mode, it opens on the compact Player, and closing that shows the tabs.
- [ ] Scroll Albums, Songs and the queue with a finger: nothing plays or moves in the queue. A tap on a song plays it; its … button and a long press open the same menu.
- [ ] In the Player's queue, drag a track by the handle at its right end: it lifts at once, the others open a gap where it would land, and letting go moves it there. Hold it near the top or bottom edge and the list scrolls, faster nearer the edge, and stops when you move away or let go. Carry one out of "You added" into the album and back. Dragging anywhere else on a row only scrolls, a tap on the handle does nothing, and no drag from a handle closes the Player or goes back. Repeat with the phone on its side.
- [ ] While carrying a track, pull down Phosh's top panel or let the screen lock: the track goes back where it was and the next touch works. Carry one while the song ends: the right track still moves. "Move up" and "Move down" in a track's … menu move it a place.
- [ ] Go through every section of Settings with a thumb, upright and on its side: a tap anywhere on a switch's row flips it (scrolling over one doesn't), a drag sideways on a slider sets it while one up or down that starts on it scrolls the page, and nothing is cut off. Change the storage limit, give an output device a new group with the on-screen keyboard, and pick an accent color.
- [ ] With two sources, the chips over Albums and the boxes in the menu at the top of Settings each take one tap. Add a music folder and sign in to a server: every field, button and link takes one tap.
- [ ] Open the Player from the strip, then close it each way: the chevron, a pull down on the artwork, Escape on a keyboard. Switch between Playing, Queue and Lyrics, and drag the seek bar.
- [ ] Turn the phone on its side with a song playing: the tabs and the strip share one bar, and the Player keeps open with the cover beside the controls.
- [ ] Open Search, the Songs filter and New playlist with the on-screen keyboard: the field stays in view. Sign in with it, too.
- [ ] On a Linux desktop, drag the window small: below 640 wide or 420 tall the compact layout takes over, and back above it the desktop's returns. A floating window keeps its buttons clear of the gear.

## Windows
CI builds and runs the tests; nothing below has been tried on real Windows yet.
- [ ] `Ond.exe` has the icon in Explorer and the taskbar; no console window opens.
- [ ] The volume flyout's media panel shows the track and cover, and its buttons and seek work; keyboard media keys work.
- [ ] Password survives a relaunch (Credential Manager).
- [ ] Segoe UI is the UI font; Japanese titles render.
- [ ] Folder picker, "Show in File Explorer", offline free-space figure.

## Home Manager
- [ ] `programs.ond.settings` with a theme, ReplayGain and an output device mode, then `home-manager switch`: `managed.json` appears next to `settings.json` (`~/.config/ond/`, or `~/Library/Application Support/dev.solidsilver.ond/` on macOS). Ond shows those rows greyed with "Set in your Nix config"; the menu, ⇧⌘B and the output picker can't change them; everything else still can.
- [ ] Remove one from the config, switch, restart Ond: it's back to what was picked in the app before.
- [ ] Set `server` and `username` for a server you're not signed in to: Ond opens on the sign-in form with both filled in and locked; after signing in, the next start connects as usual.
- [ ] Set `offline_dir` to another folder, restart: downloads move into `Ond Offline` inside it, and nothing else in that folder is touched.

## Server features
- [ ] Navidrome "now playing" shows the track; play count increments once after half the track (or 4 min).
- [ ] Hearts and ratings show up in the Navidrome web UI; quick repeated toggles end in the right state.
- [ ] Playlists: ⌘N create, rename, delete; Add to Playlist; drag a song onto a sidebar playlist; reorder and remove persist.
- [ ] First sync: the status shows "Syncing tracks N/M" (bulk path); the palette finds songs; Songs view scrolls smoothly.

## Offline
- [ ] Download an album (⇧⌘D): ring → "Downloaded · N MB"; an album already played to the end downloads almost instantly.
- [ ] Stop Navidrome and relaunch: opens offline; downloaded tracks play; others are dimmed and skipped with a notice; reconnects by itself.
- [ ] Stop a track sync midway: downloads are NOT removed.
- [ ] Move downloads to a folder on another drive (a USB stick), relaunch: the window opens at once with "Moving downloads to …: X of Y" counting up, then "Downloads moved to …"; downloaded songs play once it's done (offline: not before), and an album downloaded meanwhile starts then.
- [ ] Quit mid-move (⌘Q), relaunch: the move carries on and finishes; the old folder ends up gone, no `.…moving` files are left in the new one, and no download is lost.
- [ ] Sign in as another user with many downloads: no hitch when it connects; switch back and that user's downloads are all still there.
- [ ] Quit while a big download or a move runs: the app is gone within a couple of seconds.

## Releases and updates
- [ ] Push an `ond-v` tag whose version isn't the crate's: the release workflow stops at its first job. With the right version, it builds and publishes "Ond X.Y.Z" with the notes from `.github/release-notes/ond/`, and GitHub's changelog starts at Ond's previous tag.
- [ ] Run Release manually with `app: rede`: macOS universal and Linux x86_64/ARM64 bundles are uploaded, Windows is skipped, and nothing is published. Repeat with `app: ond` for all three platforms.
- [ ] Push a mismatched `rede-v` tag: the first job refuses it. A matching `rede-v0.1.0-beta.1` tag publishes Rede's four archives and its own notes as a prerelease, without becoming the repository's latest stable release or using Ond's history as the initial changelog.
- [ ] Install Rede's CI bundles on macOS and Linux, launch from the app menu, relaunch with saved credentials, then uninstall on Linux. User data and Ond's installation stay untouched. Check the detailed beta gates in [docs/releasing.md](docs/releasing.md).
- [ ] A GitHub build older than the newest Ond release: Settings › About says the new version is available, shows its notes, and Download opens its page. A Rede release newer than it doesn't change that.

### Installing signed updates (both apps)

The backend is wired; until the installation UI lands, select `"updates":
"install"` in a GitHub build's settings file and use the update actions through
a developer harness. Source/Nix builds deliberately do not auto-install.
Use release builds whenever playback is involved. These are manual gates,
not claims that signed production updates have been installed successfully:

- [ ] Publish a disposable test release using an offline test signing key and
  a build embedding its public key. Check all `dist/` files have adjacent
  `.minisig` assets and verify them with minisign. With no CI key, publication
  warns and remains notify-only; with a wrong password, publication fails.
  Production signing secrets were not exercised by the automated checks.
- [ ] On macOS, try installed Ond and Rede bundles with matching Developer ID
  teams, a different team, and ad-hoc signing. Only the matching team (or an
  ad-hoc running app) can reach Ready; every archive still requires minisign.
  Try an app opened from its dmg, a translocated path and an unwritable
  `/Applications`: expect a typed fallback and no stage left behind. A bundle
  on a writable external drive under `/Volumes` must reach Ready; one on a
  read-only mounted image must report DiskImage.
- [ ] On macOS, test both architectures and a cache on a different volume.
  Restart to Update and ordinary Quit must stop audible playback and release
  the device before the helper swaps the bundle. Restart must reopen it; plain
  Quit must stay closed, including after a failed update is rolled back. Test a failed
  destination move and a failed rollback; retain the backup location reported
  at the next launch. Gatekeeper/notarization and `open` need real bundles.
- [ ] On Linux x86_64 and ARM64, test both install.sh layouts (`~/.local`, and
  an unwritable `/usr/local`) plus a loose unpacked binary. Installation should
  refresh desktop entries/icons for a prefix, preserve the old binary on
  failure and relaunch the correct path only for Restart. Test Restart and Quit
  while playing; ordinary Quit must stay closed even after rollback.
- [ ] On Windows x86_64, test Ond's executable rename/relaunch on a real desktop,
  the new process waiting for its predecessor before opening redb, `.old`
  cleanup after the previous process exits, a read-only directory and a
  failed replacement/relaunch with rollback. Rede has no Windows release and
  must report UnsupportedPlatform rather than attempt to fetch Ond's archive.
  Keep the old process alive: startup must stop after at most 30 seconds and
  leave its database untouched. Invalid `--after-update` arguments must not wait.
- [ ] Interrupt downloads and relaunch; skip or change channel/mode during a
  download and after Ready. No partial, skipped or superseded update installs.
  Try missing, corrupt and wrong-file signatures, including a genuinely signed
  older archive served under the new asset name and a signed comment missing
  its `file:` field. Progress stops repainting
  when I/O stops; paused/ready/failed/fallback states settle to idle.

Automated tests use a committed throwaway public key and signature (the test
secret was discarded), RangeServer downloads, pure platform/layout planners,
and the actual Unix helper against fake bundles/binaries. They exercise
signature rejection, partial cancellation, stale/skip cleanup, exit waiting,
layout installation and rollback without replacing this development app.
Native playback, signing identities, Gatekeeper, desktop integration and
Windows process/file-sharing behavior still need the checks above.

Backend validation on 2026-11-14 used an Apple Silicon macOS host. The shared
crate compiled natively and for `x86_64-unknown-linux-gnu` and
`x86_64-pc-windows-gnu` (Rust 1.99.1 targets, Zig C cross compiler). The
`x86_64-pc-windows-msvc` attempt stopped in the existing aws-lc-sys TLS
dependency because Windows SDK headers (`windows.h`) were absent; rerun it
on a Windows/MSVC builder. Linux ARM64 compilation/runtime and Windows/macOS
Intel runtime were not exercised. The full apps were checked on the native
host; the cross checks covered shell, including its platform installers.


## Analysis
- [ ] Settings → Library → Analyze library: progress, pauses while playback buffers; album pages show `DR · LUFS` and, only when suspicious, a "likely upsampled / lossy source" chip.

## Visualizer (Settings › Experimental)
- [ ] ⌘T opens the chosen one; ← → switch with its name showing briefly; the choice is there after a restart. Shuffle changes it at each new track.
- [ ] Apple-silicon laptop, full screen (F): smooth at the display's rate (120 Hz on ProMotion); the fans stay quiet.
- [ ] Surface Pro 6 (Intel iGPU, Linux, Vulkan), full screen: Flow and Particles stay smooth; the log doesn't say the pictures fell back to 8-bit.
- [ ] A quiet recording (classical, solo piano) still moves; a track with a kick drum makes Flow and Particles jump on the beat.
- [ ] The cover, title, artist and album show bottom-left for a few seconds when a track starts, then fade.
- [ ] Paused: the picture holds still and the app goes back to its idle frame rate.

## Rede playback

Use a release build with an Audiobookshelf account. The opt-in live test and
its progress cleanup are described in [Rede playback](docs/rede/playback.md).

- [ ] Listen at 0.5×, 1×, 1.5×, 2× and 3×: pitch stays natural, speech stays intelligible, and skips and seeks land where the scrubber says.
- [ ] Play a single-file m4b and a book split across files. Listen through a file boundary for a gap, repeated speech or missing speech; chapters need not line up with files.
- [ ] Pause for more than five minutes, then resume: it rewinds five seconds by default. Set rewind to 0 and try again. A short pause does not rewind.
- [ ] Space, Left/Right, Shift+Left/Right and the bracket keys work; changing the skip intervals and speed survives a relaunch. Typing in an editable field does not control playback.
- [ ] Restart ABS during listening: the next report reopens a session without interrupting the audio. Interrupt the network, keep listening from buffered audio, reconnect and confirm the final position reaches ABS.
- [ ] Switch books, stop, sign out and quit: the old session closes when reachable, and resuming keeps the final position. At the end the book is finished on ABS.
- [ ] Leave the library and book page paused: CPU settles and the UI does not keep repainting. Resize to the minimum window and inspect the title bar and the Playback popover.

## Rede: volume and signing in

By ear, with a real output device; the sign-in checks need a live server.

- [ ] Set the volume in the Playback popover and with ⌘↑ / ⌘↓, mute and unmute with the speaker, and relaunch: the level and the mute survive. Start a sleep timer at 40% and listen to the last ten seconds: the fade goes down from 40%, not from full, and cancelling it (or Extend 10 minutes) comes back to 40%.
- [ ] Sign in to an Audiobookshelf server on this network by its bare host (`192.168.1.5:13378`, `nas.local`) and one on the internet by its name (`books.example.com`): once the server answers, the field shows the full address that worked. A public host with no certificate must not be tried over plain http.

## Rede M2: sleep, window modes and macOS controls
Run Rede in release mode. These checks need a real output device and, for
streaming/session persistence, an Audiobookshelf account; automated fixtures
and snapshots do not sign in to a server.

- [ ] Start a sleep timer, hide or minimize Rede through the final minute, and listen for a smooth ten-second fade followed by pause. Show it again: resume is audible at the original volume and starts ten book seconds before the fade ended; restart Rede and confirm that saved position.
- [ ] Choose End of chapter on a chapter spanning two audio files, change speed to 1.5× and then 0.75×, and confirm it still pauses at that chapter's end. Test the final chapter too: sleep must leave the book unfinished with the rewound position.
- [ ] During the final-minute notice, click Extend 10 minutes once. The fade stops, volume returns, and the countdown gains ten minutes. Cancel a fading timer and confirm volume returns. Step the Sleep timer popover's Custom length and start it; on Settings › Playback (⌘,, the account menu, or Settings… in the Playback popover) change Rewind after sleep. Both survive relaunch.
- [ ] Switch Full / Player / Mini using buttons, ⇧⌘N, ⇧⌘M and ⌥⌘1/2/3 (Ctrl/Alt equivalents elsewhere). Mini stays above other windows, drags by the cover, stays square while resizing, and double-click returns to its originating mode. Each mode restores its geometry, including after relaunch; test a maximized Full window on Linux.
- [ ] In Player, check the large cover, book/chapter titles, both progress bars, chapter/skip/play controls, speed and sleep menus in light and dark. In Mini check chapter text, skip/play controls and the extension notice at the smallest size. Check keyboard and screen reader focus, including ⌘/ and Escape for the shortcuts list.
- [ ] macOS Control Center shows Rede's book title, chapter subtitle, chapter number/count where supported, cover and whole-book duration/elapsed time. At 1.5× its progress advances at the real speed; pause and buffering stop the clock. Scrubbing seeks to the same whole-book position across chapters/files. Switching books must not show stale artwork.
- [ ] Change Rede's skip intervals; Control Center's skip commands use the new preferred intervals. F7/F8/F9 and headphone play/pause/skip work with Rede hidden and minimized. Repeat after a sleep stop, and confirm pause/play commands are idempotent.
- [ ] Ond retains its existing macOS controls: next/previous tracks, skip commands disabled, unity playback rate, artwork and seeking, including while hidden.

## Rede: the player in the title bar

- [ ] Drag the window by the title bar's empty parts, including the wide stretch between the capsule and the chapters toggle, and by the capsule (not its scrubber, cover or chips); double-click them to zoom. In full screen the transport moves to the window's edge.
- [ ] Hover the capsule's cover: it dims with the Player's glyph and a tooltip; click it and the Player opens. Mini is ⇧⌘M, and a button in the Player's bar; both return to the full window as before.
- [ ] Click the speed chip and the sleep chip: their menus open beside them. Start a timer: the sleep chip lights with the minutes left ("End" for the chapter's end), counts down, and goes back to the moon when cancelled.
- [ ] Drag the capsule's scrubber through an hour-long chapter at 1440, 1920 and full-screen widths: the times follow the drag and the release lands where they said. Arrow keys, Home and End move it when it has focus.
- [ ] Resize from the widest to the smallest window: the capsule grows to 1000 points and no more, stays centred on the window as the sidebar folds and the chapters column opens, and shrinks without anything overlapping. On macOS the chapter buttons and the cover stay down to the smallest window; inside the capsule the book's time left goes before the chapter's name is cut, then the title.
- [ ] Click the chapter's name: the chapters column opens on Chapters with the playing one in view. Click a chapter: playback goes to its start. Toggle with the button and ⌥⌘U; the choice survives a relaunch. In a narrow window the column is a sheet that Esc or a click outside closes.
- [ ] Play a book with a hundred or more chapters (the test server has one with 178): the column scrolls smoothly and the title bar's book line drops its chapter breaks rather than turning into dashes.
- [ ] On Linux, with the window buttons on the right and on the left, nothing in the title bar runs under them.
- [ ] The sidebar: fold it with its button and ⌥⌘S, relaunch, and it stays as left. Narrow the window and it becomes the rail with no expand button; widen it and the full column returns. The account at its foot shows the server while connected, a turning spinner while syncing (which stops after half a minute if the sync stalls), and "Offline · retrying" with the network off, back to the server when the next sync gets through. Its menu has Sync now, Keyboard shortcuts and Sign out, and opens up from the foot. The ? beside it and ⌘/ open the shortcuts.

Rede's output device picker is deferred: Ond's current panel combines device
preferences and bit-perfect controls. Rede continues following system output;
select AirPlay or another output in the system controls for now. Bookmarks
(⌘B / Ctrl+B) and search (⌘K / Ctrl+K) are implemented.

## Rede Linux beta

- [ ] On Phosh, launch the Flatpak from the app drawer. Play a streamed book and check the speaker, pause, resume and seek. Repeat with a complete download, then restart offline and resume it. On a system running both PulseAudio and PipeWire, check the active speaker with `pactl list sink-inputs`.
- [ ] At 360 points wide, open Settings and reach every section. Reorder and hide tabs in Appearance, relaunch and check the order. Back and the edge swipe should leave detail pages and stop at tabs.
- [ ] Download a large book you haven't played and check progress before completion. Repeat with a book already fully cached by streaming. That download may finish immediately. Restart offline and play both.
- [ ] Open a series with a long name and a long book title in progress. Check that Resume fits and both columns stay inside the window. Open a book and check the centered cover and title.
- [ ] Compare the keyboard opening in Search and when renaming a source. Check that the search hint and typed text line up with the icons, then tap a result.
- [ ] In the Player, switch between artwork, Chapters, Bookmarks and Info. The scrubber and playback buttons should stay put. Scroll to another chapter and play it. Add a bookmark and check that the message leaves the controls accessible.
- [ ] On Phosh, turn the phone on its side with a book playing: the tabs and the strip share one bar. Open the Player upright, then rotate both ways: it stays open, with the cover beside the controls on its side and nothing cut off. Open the chapters on its side and play one.
- [ ] On Phosh, ask to remove every download, to sign out and to remove an account: each question fits between the screen's edges with both its answers.
- [ ] On Phosh, the title bar shows no close button beside Settings, in the library and in Settings. On a desktop, a floating window narrower than 640 still shows its window buttons; maximized, it shows none.
- [ ] After the Flatpak is installed, Phosh's app drawer lists Rede with "Show only mobile-friendly apps" on, and GNOME Software shows it as adaptive.
- [ ] Lock the phone while a book plays. The lock screen's media controls show the book, the chapter line and the authors with the cover; play/pause works, and next/previous skip forward/back by Settings' intervals. Change speed and check the position still tracks on the lock screen. Repeat in the Flatpak: the cover must show there too.
- [ ] The quick-settings media widget shows the same; its seek (where offered) lands on the book's timeline across chapters and files. It offers no way to raise Rede (`busctl --user get-property org.mpris.MediaPlayer2.rede /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2 CanRaise` is false). At 3× the widget's position keeps pace between updates, and `playerctl -p rede position` read twice a few seconds apart moves by three times the gap. `playerctl -p rede stop` pauses and keeps the place; `playerctl -p rede play` then resumes there. `playerctl -p rede position 99999` past the end does nothing.
- [ ] Let a book play to its end. The lock screen and widget drop next, previous and seek; a headset Previous does nothing, and the book stays finished on ABS.
- [ ] With wired and Bluetooth headsets, play/pause toggles and the next/previous buttons skip by the intervals rather than changing chapter.
- [ ] Set idle suspend to its shortest delay, play a book and lock the screen. Playback continues well past the delay. Pause, and the phone suspends on schedule again; repeat after stopping and after signing out. `gdbus call --session -d org.gnome.SessionManager -o /org/gnome/SessionManager -m org.gnome.SessionManager.IsInhibited 4` reports true only while playing.

- [ ] Password sign-in works with a running, unlocked Secret Service keyring (GNOME Keyring or KWallet); quit and relaunch without signing in again.
- [ ] Test the installed Linux archive and the Flatpak separately. Check that `gio mime x-scheme-handler/rede` lists `dev.solidsilver.rede.desktop`. On Phosh, check the browser prompt and app switching with touch.
- [ ] With `rede://oauth` allowed on the server, try OpenID alone and alongside password sign-in with auto-launch enabled. Finish in the browser and approve opening Rede. Check that the original window loads the library and that a restart keeps the account.
- [ ] Quit Rede while the browser is open and finish within five minutes. The browser should launch Rede and finish the pending sign-in. Repeat after cancelling the attempt in Rede and confirm the old link cannot sign in.
- [ ] With only the shared `audiobookshelf://oauth` allowed, check that Rede explains how to enable its own redirect. Keep authorization URLs, codes and tokens out of bug reports.
- [ ] PipeWire playback, speed, voice boost and silence removal work; repeat on ALSA where available. Output follows the system device.
- [ ] On Wayland and X11: app icon/menu entry, dragging and resizing, Full/Player/Mini, keyboard shortcuts and idle CPU. Media keys play, pause and skip by the skip intervals; `playerctl -p rede metadata` shows the book.
- [ ] Download, quit, disconnect, relaunch and listen offline; reconnect and check progress and listening sessions on ABS.

## Ond on Phosh

Install `target/flatpak/Ond-<version>-aarch64.flatpak` ([how](packaging/flatpak/README.md)).

- [ ] Launch Ond from the app drawer; it's listed with "Show only mobile-friendly apps" on, and GNOME Software shows it as adaptive. Play a streamed song and a downloaded one and check the speaker, pause, resume, seek and next. `pactl list sink-inputs` shows Ond on the active output.
- [ ] Lock the phone while a song plays. The lock screen's media controls show the title, artist and album with the cover; play/pause, next and previous work, and the cover changes with the song. The quick-settings media widget shows the same, and its seek (where offered) lands. Repeat with a song whose cover Ond hasn't shown yet.
- [ ] Open the Player on the speaker: a small line over its tabs says Speaker. Connect Bluetooth earbuds while a song plays: the line has their name and the Bluetooth icon within about a second. Plug in wired headphones, then disconnect everything: it follows each time, also while paused and with the phone on its side. The name is one you'd recognise, not `alsa_output.…`; if it isn't, note what `pactl list sinks` has for that sink's Description, ports and Active Port.
- [ ] On a Linux phone, play a long track on Bluetooth earbuds, then disconnect them: it carries on (or waits paused) on the speaker after at most one short gap, and a pause is heard at once, not a third of a second late. Connecting them again gives at most one gap too, and no more follow.
- [ ] With Ond and Rede both open and playing on different outputs (`pactl move-sink-input`), Ond names its own.
- [ ] `systemctl --user restart pulseaudio` (or `pulseaudio -k`) during a song: after a moment it carries on where it was, and the line comes back. Repeat while paused: it stays paused, and play works. `top` shows no thread of Ond's busy meanwhile. If music doesn't return until Ond is relaunched, the server made a new socket that the sandbox can't see: say so in the report.
- [ ] Play, pause, skip and seek for a few minutes with other apps busy, then read Ond's log: no run of `snd_pcm_avail_delay … I/O error (5)`, at most an underrun said once with a count.
- [ ] With wired and Bluetooth headsets, the play/pause button toggles and next/previous change songs, with the phone locked and unlocked.
- [ ] Set idle suspend to its shortest delay, play a queue of several songs and lock the screen. Playback goes on well past the delay and from song to song, also where the next isn't gapless (a different sample rate, or a slow server).
- [ ] Still locked: pause from the lock screen, and the phone suspends on schedule. Wake it, press play on the lock screen without unlocking, and it stays up past the delay again. Repeat the suspend check after the queue ends, after signing out and after quitting. `gdbus call --session -d org.gnome.SessionManager -o /org/gnome/SessionManager -m org.gnome.SessionManager.IsInhibited 4` reports true only while playing (allow a couple of seconds).
- [ ] Sign in to a server, quit and relaunch: still signed in, with the keyring unlocked. Repeat after restarting the phone.
- [ ] Add `~/Music` as a music folder through the folder picker: Settings › Sources shows its real path, not one under `/run/user`, and it scans and plays. Copy an album into it: it appears without Rescan. Nothing in the folder is changed by Ond.
- [ ] Add a folder outside `~/Music` (an SD card, say): it scans and plays, is still there after a relaunch and a restart, and Rescan finds new files.
- [ ] Move downloads to another folder, relaunch and play one offline. Show in File Manager opens the folder. Export a playlist as M3U into `~/Music`.
- [ ] Settings › Output lists no devices and offers no bit-perfect switch, and Ctrl+Shift+B on a keyboard says bit-perfect isn't available; playback carries on. Settings › About says updates come from the package manager.
- [ ] On desktop Linux (the archive or Nix), automatic suspend is held off only while music plays, and choosing Suspend from the system menu still suspends.

## Rede OpenID sign-in on macOS

These checks require a person signing in to an identity provider. Automated
checks use local fake ABS servers only. Do not put a password, verifier, state,
code or token in terminal commands, screenshots or bug reports.

Build and launch a dev bundle (release code, ad-hoc signature, no archives):

```sh
scripts/bundle-rede-macos.sh --dev
open target/bundle/Rede.app
```

`cargo run -p rede` does not register the bundle's URL schemes and cannot receive
the OAuth redirect. Launch the bundle with `open`. If another Audiobookshelf app
owns `audiobookshelf://`, choose Rede in macOS's handler prompt or explicitly
select Rede as that scheme's handler for the fallback test. `rede://` avoids
this shared-scheme ambiguity. Ad-hoc bundles may need approval in macOS Privacy
& Security on first launch. Keep the keyring unlocked; Rede must save the
pending transaction before it opens a browser.

- [ ] Enter the server address and click Sign in. Test servers with OpenID only,
  local only, and both methods: only enabled methods appear, the configured
  OpenID button text is used, local appears first unless OpenID auto-launch is
  enabled, and a configured custom message is readable. With auto-launch on,
  discovery opens the browser once; Cancel leaves the methods available.
- [ ] Allow `rede://oauth` in ABS's OpenID mobile redirect URIs. Click the OpenID
  button, finish sign-in in the system browser, approve opening Rede, and confirm
  the library loads. Restart Rede and confirm it resumes with stored tokens.
- [ ] Leave ABS's default whitelist (`audiobookshelf://oauth` only). Sign in and
  confirm the waiting screen says the server uses `audiobookshelf://oauth` and
  that the admin can add `rede://oauth`. Finish through that fallback scheme.
  A different server error must produce an error without retrying the fallback.
- [ ] While Rede is already running, finish browser sign-in: the Apple Event
  reaches its inbox and the waiting screen completes. Repeat, but quit Rede
  after the browser opens and before finishing. The redirect must launch the
  bundle, recover its pending verifier/session from the keyring, and finish the
  same login. Repeat with each scheme. Finish within five minutes.
- [ ] Cancel while waiting; finish the old browser page afterward. The late
  redirect is ignored and cannot sign in. Start again and wait five minutes:
  the spinner stops, the attempt times out, and retry creates a fresh attempt.
  Quit while waiting, leave it for five minutes, then finish: the expired
  transaction is discarded on launch. Deny access at the provider and confirm
  Cancel/timeout remains available if it does not return to Rede.
- [ ] Confirm an ABS version below 2.26 is refused and a version below 2.36
  retains the existing warning. Inspect `~/Library/Logs/Rede/rede.log` for
  value-free unmatched-redirect messages and no OAuth credentials.

`scripts/bundle-rede-macos.sh` without `--dev` also builds Rede's zip and dmg;
`--universal` builds both architectures. Ond continues to use its unchanged
`scripts/bundle-macos.sh` and `packaging/macos/Info.plist.in`.

## Rede speech processing (M3)

These checks need real output and a person listening. Use a release build.
The switches are on Settings › Playback (⌘,) and in the Playback popover
(the speed chip, or the Player's speed pill), which also says how much skip
silence has saved in the book.

- [ ] Listen to speech with both switches on at 1×, 1.5× and 2×. Consonants stay
  clear, quiet passages are audible, stereo placement stays steady and loud
  peaks do not crackle. Compare with each switch off.
- [ ] Use long pauses, room tone, very quiet narration and a music-heavy intro.
  Long quiet runs shrink to about 200 ms of source time; short pauses and
  music retain their rhythm. Listen for clicks or pumping at the cuts.
- [ ] Include a pause crossing a gapless file boundary and an entirely quiet
  file/tail. Playback advances without stalling; chapters, scrubber, source
  position and progress jump by the removed time. The saved-time readout moves
  only when that cut reaches output, and stays correct after changing speed.
  At 3×, include a quiet middle file shortened below 100 ms of output: the
  following file must still start, including under CPU load.
- [ ] Toggle each switch while playing and paused; seek into and out of a long
  pause, change speed, and cross a file boundary. No old buffered speech leaks
  through a seek, pause remains paused, and settings survive a relaunch.
- [ ] Check the chapter sleep timer near a removed pause; it follows book time.
  Check a minutes timer separately; it follows elapsed listening time.
- [ ] Play music in Ond with its default settings and compare its usual output
  and signal path; neither speech stage is enabled there.

## Rede M3: bookmarks and reconciliation

Use a release build, a dedicated Audiobookshelf account and a second client
(such as a phone).

- [ ] Add a bookmark with ⌘B (in the full window, the Player and Mini), with
  Add bookmark on the Bookmarks tab, and with the Player's bookmark button.
  The default title is the chapter (the row shows the time), and a toast confirms it with the time; its
  Show opens the tab. Rename one from its … menu and from a right-click (Enter
  keeps it, Esc doesn't, an empty title isn't taken), jump to it with a click,
  then delete it and use the toast's Undo. Verify the same changes on the
  phone, including a fractional-second bookmark.
- [ ] Add, rename and delete on the phone, then focus Rede without waiting five
  minutes: its Bookmarks tab reflects the phone. Repeat with an ABS version
  before 2.36 to exercise the `/api/me` fallback.
- [ ] Disconnect the server, make several bookmark edits, quit and relaunch.
  They remain visible locally. Reconnect and confirm they arrive in order and
  deleted bookmarks remain deleted. Edit the same title on the phone while Rede
  is offline: the phone wins on reconnect. A phone deletion defeats a local
  rename rather than resurrecting it.
- [ ] Pause Rede, listen on the phone for more than a minute, and focus Rede.
  It stays paused at the newer position and offers "Picked up where you left off
  on another device, … in." as a toast with Undo; clicking the toast away keeps
  the newer position and the offer doesn't come back. Repeat by quitting/reopening Rede and by resuming a
  paused book; resume asks the server first but plays within about 2.5 s even
  when the server is slow or unreachable.
- [ ] Undo that reconciliation. The old local position returns in Rede and on
  the server; focusing again and restarting Rede must not bring the old phone
  position back. Repeat after the phone finished the book: Undo restores the
  unfinished local position, except inside ABS's automatic finish threshold.
  This also confirms ABS honours the `lastUpdate` Rede sends with the
  un-finish reset; if it doesn't, the book can jump to the start.
- [ ] Change the phone position while Rede is actively playing the same book:
  Rede keeps playing from its local position and reports it. Pause Rede and
  listen later on the phone: the next pull can adopt that newer position.
- [ ] Make a newer local offline position and reconnect after an older phone
  position: local wins and is reported. A server change of exactly one minute
  or less updates paused progress without the reconciliation toast.
- [ ] Sign out or switch accounts while pulls are pending: no old bookmark or
  reconciliation result appears in the new session. Offline network errors are
  quiet after the first; a server refusal or local storage error is shown.
- [ ] Make the server refuse a bookmark edit outright (e.g. remove the
  account's access to the library): the error shows once, the edit is dropped
  and later edits still sync. A 401 or 403 from a lapsed proxy or SSO session
  keeps the edits queued instead. A server answering 5xx is retried less and
  less often, up to every 10 minutes.

The opt-in `abs::a_real_server_round_trip` test uses one login and one explicit
refresh, creates/renames/lists/deletes a fractional bookmark, exercises progress
including finishing, un-finishing and starting over, and cleans the dedicated
account back to zero bookmarks and progress. It refuses
to run against an account that already has progress or bookmarks, so use a
throwaway one. Run with `ABS_TEST_URL`, `ABS_TEST_USER` and `ABS_TEST_PASSWORD` in
the environment: `cargo test -p abs --test live -- --ignored --nocapture`. It
requires no audio hardware. Never include the environment values in logs or
reports.

## Rede: finishing a book

The three writes behind marking a book finished, marking it unfinished and
starting it over have no interface yet, so they are checked by the live test
above (`settle` in `crates/abs/tests/live.rs`), on a throwaway account and a
real server. It confirms what the code relies on: a finish is stored with the
client's `lastUpdate`; clearing a finish resets the position to 0 and drops a
position sent with it, so the place has to follow in a second write; and a
place within ABS's ten-second end threshold finishes the book again, which
limits un-finishing a book left at its very end. Everything else (the log,
replay after an outage, the optimistic positions, the pull that races the
write) runs against fakes in `cargo test -p rede`.

## Rede: downloads and offline

Drive these from the book page's Download button, a cover's right-click
menu, the Downloads place and Settings › Downloads. Use a release build
whenever audio plays.
The automated coverage uses RangeServer for files and JsonFake for ABS, and
checks the store, file sources, journal migration, timestamped local sessions,
old-server fallback, limits and removal policy without audio hardware.

With a throwaway ABS account and a real output device:

- Download a single-file m4b and a book split across several files. Interrupt a
  download, restart Rede, reconnect and verify its bytes resume and all tracks
  and chapters are available. Pause/resume and retry should preserve the files.
  The book page's button and the Downloads place's rows should move only as
  bytes arrive, and stop moving when nothing does.
- With the server unreachable, the library and Home fade the books that aren't
  downloaded; their pages say "Not downloaded", a card's resume says "This book
  isn't downloaded.", and downloaded books play as usual. "Remove all
  downloads" in Settings asks first and frees the folder Settings names.
- Play a complete download online. Confirm playback uses disk while ABS still
  records a server play session. Let a streamed book finish caching, then pin
  it and confirm the store hard-links it on the same volume (copies across
  volumes) without another transfer.
- Quit, make the server unreachable, and start again. Library, Home and saved
  book pages should remain. Seek and cross a file/chapter boundary in a complete
  download; a partial or absent download should say "This book isn't
  downloaded." Verify automatic reconnection without a new sign-in.
- Listen offline, pause, restart, listen again, then reconnect. Check ABS's
  listening statistics count each interval once. Interrupt a local-all response
  and retry; its stable session id must prevent duplicate statistics. Listen
  more after an acknowledged batch and confirm ABS receives cumulative time.
- Advance progress on another device after the last offline report. Reconnect
  with Rede paused: the older local session should contribute statistics without
  moving the newer server position back. Inspect request timestamps without
  recording tokens or full download URLs.
- Reject `/api/session/local-all` with 404/405 (or use an older server). Positions
  should still replay once through progress updates. Partial local-all results
  should acknowledge successful sessions and retain failed ones for retry.
- Expire an access token while files are queued. Confirm a rejected download
  refreshes credentials and resumes, and subsequent URLs use the new token.
  Include parallel files whose old-token rejections arrive after another file
  succeeds with the refreshed token: there must be no second refresh from the
  stale rejection, and a later book must still be able to refresh when needed.
  Check logs for accidental credentials.
- Set a small storage limit and verify pending files wait until the limit is
  raised or downloads are removed. "Remove downloads when finished" starts off;
  enable it through the preference Action and confirm both listening to the end
  and MarkFinished unpin the book. Signing out should keep all other downloads
  and the shelf; another account must never see or change those pins.

## Rede: listening stats

The Stats place reads `GET /api/me/listening-sessions` and this computer's
progress log. The automated coverage checks paging and decoding against
JsonFake, the counting with a fixed clock, and that every state draws; these
need a real server and a real history:

- With an account that has listened in the ABS web player or another app,
  open Stats. The total, the busiest days and the top books should match the
  server's own stats page (ABS counts days by the server's time zone, Rede by
  this computer's, so a day either side of midnight may differ).
- Listen for a few minutes in Rede, reopen Stats after five minutes, and check
  the time moved on. Then work offline, listen to a downloaded book, open Stats:
  it should say only this computer's listening is counted, and the offline
  minutes should be there. Reconnect and check they aren't counted twice once
  the local session has synced.
- An account with thousands of sessions should open the page in a few seconds,
  without the window stalling.

## Rede: server Overview (admin backend)

Run these against Audiobookshelf 2.37.2 with the Overview UI connected to
`Action::Server` and `ViewCtx::server`. They need a real server and another
client; the automated fake-server tests cannot check its scanner or devices.

- [ ] Sign in as root or admin: the account has a Server place, labelled with
  its server name. A user or guest account has none. Change an admin to a user
  in the web client, refresh Overview (or attempt a scan), and verify the 403
  removes the place after rechecking authorization.
- [ ] Open Server, start a library scan and watch it start, run and finish live.
  A scan has elapsed time without a progress percentage. Its finished result
  stays after closing/reopening Server; its books and library counts sync.
- [ ] Start another scan and cancel it. Verify it stops on the server; cancel
  goes over the socket, with no HTTP cancel request. Also try Rescan everything
  and verify the scan request has `force=1` only for that action.
- [ ] Play on another client: its user, book, position and device appear in
  Listening now. Stop playback and close that client. With two clients for
  the same user, closing one must not remove the other from Online users.
- [ ] Expire the access token while Server is open, then reconnect. Verify
  `Token expired` refreshes and reauthenticates with the rotated access token,
  and the rotated refresh token survives restarting Rede. Inspect verbose logs
  and the WebSocket URL: no token appears in either.
- [ ] Disconnect the server while the page is open, restore it, and verify
  reconnect restores live tasks/listeners. With WebSockets blocked, verify
  the account goes offline and page work stops rather than continuing to poll.
  Unblock the socket and verify a successful retry sync restores the live page.
- [ ] Close Server: the socket closes and there are no further page polls or
  repaints. Repeat with sign-out and account switch. A network failure marks
  the account offline and stops the socket; a successful retry sync reconnects
  while Server remains open. The last-seen timestamp remains visible offline.

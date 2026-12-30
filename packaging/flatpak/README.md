# Ond and Rede as Flatpaks (aarch64, for Phosh)

Flatpaks of Ond and Rede for Linux phones. The Release workflow builds a bundle
for each release on an ARM runner and attaches it; the same script makes one
here from the working tree as it stands. A separate workflow collects the
newest Ond and Rede bundles into a signed repository on GitHub Pages, so
`flatpak update` installs later releases. They target the Freedesktop 25.08
runtime, which Phosh distributions (postmarketOS, Mobian, PureOS) can install
from Flathub.

## Build

```sh
scripts/bundle-ond-flatpak.sh
scripts/bundle-rede-flatpak.sh
```

Both run `scripts/bundle-flatpak.sh` with the app's name. It builds
`Containerfile` into `localhost/rede-flatpak-builder:trixie` the first time
(Debian trixie, the Rust toolchain, ALSA, PipeWire and fontconfig headers,
flatpak, and the Freedesktop Platform and SDK), then runs
`build-in-container.sh` in it:

1. `cargo build --release --locked` for the app's package, with the source
   mounted read-only and the target dir in the `rede-flatpak-target` volume.
   `OND_DISTRIBUTION=flatpak` (or `REDE_DISTRIBUTION`) is set, so the app doesn't
   look for updates it couldn't install over the read-only `/app`;
2. lays out `/app` (binary, desktop entry, metainfo, icons, licences) with
   `flatpak build-init` and `build-finish`;
3. checks the binary against the runtime: every `NEEDED` library resolves with
   the runtime's own loader, the glibc symbol versions fit, and the libraries
   loaded at run time are there (Wayland, xkbcommon, EGL, Vulkan, the ALSA pulse
   plugin, PipeWire's SPA plugins). A miss fails the build;
4. `flatpak build-export` into a repo in the volume, then `build-bundle` to
   `target/flatpak/<App>-<version>-aarch64.flatpak`.

What differs between the apps is the `case` at the top of
`build-in-container.sh`. They share the image and the volumes, which keep the
names they had when only Rede used them; each has its own layout and repo
(`flatpak-ond/` and `flatpak/` in the volume). Sharing one cargo target dir
compiles the dependencies once. Two things keep that safe: runs take turns on a
lock, and when the checkout differs from the last build's, the workspace's own
crates are compiled afresh, since cargo goes by file times and every checkout is
mounted at the same path.

On a Mac the build runs in the `podman-machine-default` VM (start it with
`podman machine start`). If the podman client can't reach the machine, the
script runs the same commands inside it over `podman machine ssh`.

After an edit, rerun the same command: only the changed crates recompile and
relink, and the Flatpak steps take seconds. `REBUILD_IMAGE=1` rebuilds the image
(a new runtime point release, new headers). `podman volume rm
rede-flatpak-target rede-flatpak-cargo` starts both apps' caches over.

## Install on the phone

Add Flathub for the runtime and Ond's repository for the apps:

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak remote-add --user --if-not-exists ond https://solidsilver.github.io/ond/ond.flatpakrepo
flatpak install --user ond dev.solidsilver.ond     # or dev.solidsilver.rede
```

If Ond or Rede was installed from a `.flatpak` bundle before, move it to the
repository once with `flatpak install --user --reinstall ond
dev.solidsilver.ond` (or `dev.solidsilver.rede`). This keeps the app's data.

A downloaded bundle still works on its own: copy it across and run `flatpak
install --user ./Ond-<version>-aarch64.flatpak`. Bundles name Flathub as their
runtime repo, so the runtime and the GL extension come from there on first
install. The app then shows in Phosh's app grid. Reinstalling a newer bundle
replaces it; `flatpak uninstall --user dev.solidsilver.ond` removes it (add
`--delete-data` to drop `~/.var/app/dev.solidsilver.ond`).

Logs: `flatpak run --env=RUST_LOG=debug dev.solidsilver.ond`, or the log files
under `~/.var/app/dev.solidsilver.ond/.local/state/ond/logs/` (`rede` for Rede).

## Browser sign-in (Rede)

Allow `rede://oauth` in Audiobookshelf's mobile redirect URIs. Unlock the
keyring, start the installed app and choose the server's OpenID sign-in
button. Finish in the browser and approve opening Rede. If the browser
stays in front, switch back to Rede.

If the browser cannot open the link, run `gio mime x-scheme-handler/rede`
on the phone. It should list `dev.solidsilver.rede.desktop`. If another app
owns the scheme, choose Rede in the browser's app picker. Keep callback
URLs private. They contain a short-lived authorization code.

## Sandbox

Both apps:

| Permission | Why |
|---|---|
| `--socket=wayland`, `--socket=fallback-x11`, `--device=dri` | The window, and GPU rendering through wgpu (Vulkan where the driver has it, GLES otherwise) |
| `--share=ipc` | X11 shared memory under the fallback |
| `--socket=pulseaudio` | The runtime's ALSA pulse plugin routes playback to PulseAudio or pipewire-pulse, and Ond asks the same server which output that is |
| `--share=network` | The music or audiobook server |
| `--talk-name=org.freedesktop.secrets` | Passwords and sign-in tokens in the secret service (GNOME Keyring on Phosh) |
| `--own-name=org.mpris.MediaPlayer2.ond` (or `.rede`) | MPRIS: the lock screen's and quick settings' media controls, and headset buttons |

Ond only:

| Permission | Why |
|---|---|
| `--filesystem=xdg-music:ro` | Playing and watching a music folder in `~/Music` |

Holding off suspend during playback goes through the Inhibit portal, which
every Flatpak may talk to, so it needs no permission here.

### Music folders

Ond reads music folders and never writes to them, so `~/Music` is read-only.
Folders are picked with the desktop's file chooser, which can let the app into
any other folder the user picks, so no wider access is asked for. A folder let
in that way is a path under `/run/user/<uid>/doc/`: it plays and survives
restarts, but changes made to it elsewhere aren't noticed until a Rescan.

The chooser hands out `~/Music` that way too, because it asks for write access
the sandbox doesn't give. Ond looks up the real folder and uses that when it can
read it, so `~/Music` and the folders in it are watched like on a desktop. For
music on an SD card, this does the same, if set before picking the folder:

```sh
flatpak override --user --filesystem=/run/media:ro dev.solidsilver.ond
```

Moving downloads to another folder and exporting a playlist also go through
the chooser, which gives write access to just what was picked.

### Sound

Keep the native PipeWire socket out of the sandbox. Nura can run PipeWire
with only virtual sinks while PulseAudio owns the speaker. Given both,
cpal chooses PipeWire and playback can advance silently. During playback,
`pactl list sink-inputs` should show the app on the selected output.

`/dev/snd` is left out on purpose: bit-perfect output takes the card from the
sound server, which on a phone also carries calls. So bit-perfect isn't
available in the Flatpak. Ond sees no sound cards there: the output menu and
Settings › Output list no devices and offer no bit-perfect switch, the
shortcut for it says why nothing happens, and everything plays on the system's
output, which is chosen in the system's own controls.

### Updates

The apps don't look for updates in a Flatpak; Settings says they come from the
package manager. The GitHub Pages repository is that source:

```sh
flatpak update --user
flatpak update --user dev.solidsilver.ond   # just Ond (or .rede)
```

Each published release rebuilds the repository from the newest Ond and Rede
Flatpaks. The workflow's key and local verification steps are in
[docs/releasing.md](../../docs/releasing.md).

# Rede as a Flatpak (aarch64, for Phosh)

A local, unsigned Flatpak bundle of Rede, built from the working tree as it
stands. It targets the Freedesktop 25.08 runtime, which Phosh distributions
(postmarketOS, Mobian, PureOS) can install from Flathub.

## Build

```sh
scripts/bundle-rede-flatpak.sh
```

The script builds `Containerfile` into `localhost/rede-flatpak-builder:trixie`
the first time (Debian trixie, the Rust toolchain, ALSA, PipeWire and
fontconfig headers, flatpak, and the Freedesktop Platform and SDK), then runs
`build-in-container.sh` in it:

1. `cargo build --release --locked -p rede`, with the source mounted read-only
   and the target dir in the `rede-flatpak-target` volume;
2. lays out `/app` (binary, desktop entry, metainfo, icons, licences) with
   `flatpak build-init` and `build-finish`;
3. checks the binary against the runtime: every `NEEDED` library resolves with
   the runtime's own loader, the glibc symbol versions fit, and the libraries
   loaded at run time are there (Wayland, xkbcommon, EGL, Vulkan, the ALSA pulse
   plugin, PipeWire's SPA plugins). A miss fails the build;
4. `flatpak build-export` into a repo in the volume, then `build-bundle` to
   `target/flatpak/Rede-<version>-aarch64.flatpak`.

On a Mac the build runs in the `podman-machine-default` VM (start it with
`podman machine start`). If the podman client can't reach the machine, the
script runs the same commands inside it over `podman machine ssh`.

### After a UI edit

Rerun the same command. The image and volumes are kept, so only the changed
crates recompile and relink, and the Flatpak steps take seconds:

```sh
scripts/bundle-rede-flatpak.sh
```

Or, on a Mac whose podman client can't reach its machine, the step it runs:

```sh
podman machine ssh podman-machine-default "cd $PWD && podman run --rm \
  -v $PWD:/src:ro -v $PWD/target/flatpak:/out \
  -v rede-flatpak-target:/target -v rede-flatpak-cargo:/cargo \
  localhost/rede-flatpak-builder:trixie bash /src/packaging/rede/flatpak/build-in-container.sh"
```

`REBUILD_IMAGE=1` rebuilds the image (a new runtime point release, new
headers). `podman volume rm rede-flatpak-target rede-flatpak-cargo` starts the
caches over.

## Install on the phone

Copy the bundle across, then:

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user ./Rede-0.1.0-beta.7-aarch64.flatpak   # pulls org.freedesktop.Platform//25.08
flatpak run dev.solidsilver.rede
```

The bundle names Flathub as its runtime repo, so the runtime and the GL
extension come from there on first install. Rede then shows in Phosh's app
grid. Reinstalling a newer bundle replaces it; `flatpak uninstall --user
dev.solidsilver.rede` removes it (add `--delete-data` to drop
`~/.var/app/dev.solidsilver.rede`).

Logs: `flatpak run --env=RUST_LOG=debug dev.solidsilver.rede`, or the log files
under `~/.var/app/dev.solidsilver.rede/.local/state/rede/logs/`.

## Browser sign-in

Allow `rede://oauth` in Audiobookshelf's mobile redirect URIs. Unlock the
keyring, start the installed app and choose the server's OpenID sign-in
button. Finish in the browser and approve opening Rede. If the browser
stays in front, switch back to Rede.

If the browser cannot open the link, run `gio mime x-scheme-handler/rede`
on the phone. It should list `dev.solidsilver.rede.desktop`. If another app
owns the scheme, choose Rede in the browser's app picker. Keep callback
URLs private. They contain a short-lived authorization code.

## Sandbox

| Permission | Why |
|---|---|
| `--socket=wayland`, `--socket=fallback-x11`, `--device=dri` | The window, and GPU rendering through wgpu (Vulkan where the driver has it, GLES otherwise) |
| `--socket=pulseaudio` | The runtime's ALSA pulse plugin routes playback to PulseAudio or pipewire-pulse |
| `--share=network` | The Audiobookshelf server |
| `--talk-name=org.freedesktop.secrets` | Sign-in tokens in the secret service (GNOME Keyring on Phosh) |
| `--own-name=org.mpris.MediaPlayer2.rede` | MPRIS: the lock screen's and quick settings' media controls, and headset buttons |
| `--share=ipc` | X11 shared memory under the fallback |

Holding off suspend while a book plays goes through the Inhibit portal, which
every Flatpak may talk to, so it needs no permission here.

Keep the native PipeWire socket out of the sandbox. Nura can run PipeWire
with only virtual sinks while PulseAudio owns the speaker. Given both,
cpal chooses PipeWire and playback can advance silently. During playback,
`pactl list sink-inputs` should show Rede on the selected output.

Left out on purpose: `/dev/snd`, so bit-perfect output (which takes the card
from the sound server) isn't available in the Flatpak. The in-app updater finds
`/app` read-only and won't install over it; update by installing a newer
bundle.

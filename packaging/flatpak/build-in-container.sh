#!/usr/bin/env bash
# Runs inside the builder image (see Containerfile). Builds the app named by the
# first argument (ond or rede) in release, lays it out as a Flatpak against the
# Freedesktop runtime, exports it to a local repo and writes a single-file
# bundle to /out.
#
# Mounts, set up by scripts/bundle-flatpak.sh:
#   /src     the working tree, read-only (pending edits included as they are)
#   /target  cargo's target dir and the Flatpak repos (a volume, kept between runs)
#   /cargo   CARGO_HOME's registry and git caches (a volume)
#   /out     where the bundle lands (the host's target/flatpak)
set -euo pipefail

# What differs between the apps. `permissions` are the ones only that app asks
# for; the rest are with build-finish below. README.md gives each one's reason.
app="${1:-}"
case "$app" in
  ond)
    name=Ond package=ond-player packaging=packaging/linux state=/target/flatpak-ond
    export OND_DISTRIBUTION=flatpak
    # Music folders are only ever read. Others come through the file chooser.
    permissions=(--own-name=org.mpris.MediaPlayer2.ond --filesystem=xdg-music:ro)
    ;;
  rede)
    name=Rede package=rede packaging=packaging/rede/linux state=/target/flatpak
    export REDE_DISTRIBUTION=flatpak
    permissions=(--own-name=org.mpris.MediaPlayer2.rede)
    ;;
  *) echo "usage: $0 ond|rede" >&2; exit 2 ;;
esac
APP_ID="dev.solidsilver.$app"
FDO_BRANCH="${FDO_BRANCH:-25.08}"
BRANCH="${FLATPAK_BRANCH:-stable}"
ARCH="$(flatpak --default-arch)"
export CARGO_TARGET_DIR=/target/cargo
# The toolchain stays on PATH under RUSTUP_HOME; only the caches move.
export CARGO_HOME=/cargo

# The apps share one cargo target dir, so what they have in common is compiled
# once. Runs take turns: the source stamp and the binary belong to one at a time.
exec 9>/target/.build-lock
flock 9

cd /src
# Every checkout is mounted at /src, and cargo tells a changed file by its time
# alone: one written before another checkout's last build would count as built.
# So when the checkout changes, the workspace's own crates are compiled afresh.
stamp=/target/.source-root
if [[ "$(cat "$stamp" 2>/dev/null)" != "${SOURCE_ROOT:-unknown}" || -z "${SOURCE_ROOT:-}" ]]; then
  echo "== another checkout built last: recompiling the workspace's crates"
  cargo clean --release --locked --workspace
  echo "${SOURCE_ROOT:-}" > "$stamp"
fi
version="$(cargo pkgid -p "$package")"
version="${version##*#}"
version="${version##*@}"

echo "== cargo build ($app $version, $ARCH)"
cargo build --release --locked -p "$package"
bin="$CARGO_TARGET_DIR/release/$name"

echo "== flatpak layout"
build=$state/build
repo=$state/repo
mkdir -p "$state"
rm -rf "$build"
flatpak build-init "$build" "$APP_ID" "org.freedesktop.Sdk" "org.freedesktop.Platform" "$FDO_BRANCH"
files="$build/files"
install -D -m 755 "$bin" "$files/bin/$app"
strip --strip-unneeded "$files/bin/$app"
install -D -m 644 "$packaging/$APP_ID.desktop" "$files/share/applications/$APP_ID.desktop"
install -D -m 644 "$packaging/$APP_ID.metainfo.xml" "$files/share/metainfo/$APP_ID.metainfo.xml"
mkdir -p "$files/share/icons"
cp -R "$packaging/hicolor" "$files/share/icons/hicolor"
install -D -m 644 LICENSE-MIT "$files/share/licenses/$APP_ID/LICENSE-MIT"
install -D -m 644 LICENSE-APACHE "$files/share/licenses/$APP_ID/LICENSE-APACHE"
desktop-file-validate "$files/share/applications/$APP_ID.desktop"
appstreamcli validate --no-net --explain "$files/share/metainfo/$APP_ID.metainfo.xml" || echo "(metainfo warnings above are not fatal)"

# Nura runs PipeWire without physical audio sinks alongside PulseAudio.
# Exposing its socket makes cpal prefer a silent loopback. Keep playback on
# the runtime's ALSA pulse plugin, which also works with pipewire-pulse.
# The secret service holds passwords and tokens (keyring over zbus).
# MPRIS gives the lock screen and quick settings their media controls.
# ReserveDevice1 is only asked for by bit-perfect mode, which also needs
# /dev/snd; that is left out here (--device=dri, not all), so no card is
# listed to play bit-perfect on and playback stays on the sound server.
flatpak build-finish "$build" \
  --command="$app" \
  --share=network --share=ipc \
  --socket=wayland --socket=fallback-x11 \
  --device=dri \
  --socket=pulseaudio \
  --talk-name=org.freedesktop.secrets \
  "${permissions[@]}"

if ! grep -q '^sockets=.*pulseaudio;' "$build/metadata" || grep -q 'xdg-run/pipewire-0' "$build/metadata"; then
  echo "$name needs the PulseAudio socket without direct PipeWire access" >&2
  exit 1
fi

echo "== runtime dependency check"
rt="$(flatpak --user info --show-location "org.freedesktop.Platform/$ARCH/$FDO_BRANCH")/files"
# Links, Ond's Show in File Manager and Rede's browser sign-in go out through
# the runtime's portal helper.
test -x "$rt/bin/xdg-open"
desktop="$build/export/share/applications/$APP_ID.desktop"
grep -E "^Exec=$app( |$)" "$desktop"
if [[ "$app" == rede ]]; then
  # The browser's answer comes back as a URL the exported entry must pass on.
  grep -Fx 'MimeType=x-scheme-handler/rede;' "$desktop"
  grep -E '^Exec=.*%u' "$desktop"
fi
triple="$(gcc -dumpmachine 2>/dev/null || echo "$ARCH-linux-gnu")"
case "$ARCH" in aarch64) ld="$rt/lib/$triple/ld-linux-aarch64.so.1"; [[ -e "$ld" ]] || ld="$rt/lib/ld-linux-aarch64.so.1" ;;
  x86_64) ld="$rt/lib/$triple/ld-linux-x86-64.so.2"; [[ -e "$ld" ]] || ld="$rt/lib64/ld-linux-x86-64.so.2" ;; esac
echo "NEEDED:"; readelf -d "$files/bin/$app" | awk '/NEEDED/ {gsub(/[\[\]]/,"",$5); print "  " $5}'
missing=0
out="$("$ld" --library-path "$rt/lib/$triple:$rt/lib" --list "$files/bin/$app" 2>&1)" || missing=1
echo "$out" | sed 's/^/  /'
if grep -q 'not found' <<<"$out"; then missing=1; fi
need_glibc="$(objdump -T "$files/bin/$app" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)"
have_glibc="$("$ld" --version 2>/dev/null | head -1)"
echo "binary needs up to $need_glibc; runtime: $have_glibc"
# Libraries opened with dlopen at run time (not in NEEDED): Wayland, xkbcommon,
# EGL/GL and Vulkan for winit and wgpu; the ALSA pulse plugin; PipeWire's SPA.
for lib in libwayland-client.so.0 libwayland-egl.so.1 libwayland-cursor.so.0 libxkbcommon.so.0 libEGL.so.1 libvulkan.so.1 \
           libX11.so.6 libXcursor.so.1 libXi.so.6 libX11-xcb.so.1 libfontconfig.so.1; do
  if [[ -e "$rt/lib/$triple/$lib" ]]; then echo "  ok   $lib"; else echo "  MISSING $lib"; missing=1; fi
done
if ls "$rt/lib/$triple/alsa-lib/libasound_module_pcm_pulse.so" >/dev/null 2>&1; then echo "  ok   ALSA pulse plugin"; else echo "  MISSING ALSA pulse plugin"; missing=1; fi
if ls -d "$rt/lib/$triple/spa-0.2" >/dev/null 2>&1; then echo "  ok   PipeWire SPA plugins"; else echo "  MISSING PipeWire SPA plugins"; missing=1; fi
grep -rhs 'pcm.!default\|pcm.default\|type pulse' "$rt/etc/asound.conf" "$rt/share/alsa/alsa.conf.d/" 2>/dev/null | head -3 | sed 's/^/  alsa conf: /' || true
if [[ "$missing" != 0 ]]; then echo "runtime dependency check failed" >&2; exit 1; fi

echo "== metadata"
cat "$build/metadata"

echo "== export and bundle"
# The icon validator would run under bwrap, which a rootless container cannot nest.
flatpak build-export --disable-sandbox --arch="$ARCH" "$repo" "$build" "$BRANCH"
bundle="/out/$name-$version-$ARCH.flatpak"
flatpak build-bundle --arch="$ARCH" --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo "$repo" "$bundle" "$APP_ID" "$BRANCH"
ls -l "$bundle"
echo "built: target/flatpak/$(basename "$bundle")"

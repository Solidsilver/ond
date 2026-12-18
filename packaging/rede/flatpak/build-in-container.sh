#!/usr/bin/env bash
# Runs inside the builder image (see Containerfile). Builds Rede in release,
# lays it out as a Flatpak against the Freedesktop runtime, exports it to a
# local repo and writes a single-file bundle to /out.
#
# Mounts, set up by scripts/bundle-rede-flatpak.sh:
#   /src     the working tree, read-only (pending edits included as they are)
#   /target  cargo's target dir and the Flatpak repo (a volume, kept between runs)
#   /cargo   CARGO_HOME's registry and git caches (a volume)
#   /out     where the bundle lands (the host's target/flatpak)
set -euo pipefail

APP_ID=dev.solidsilver.rede
FDO_BRANCH="${FDO_BRANCH:-25.08}"
BRANCH="${FLATPAK_BRANCH:-stable}"
ARCH="$(flatpak --default-arch)"
export CARGO_TARGET_DIR=/target/cargo
# The toolchain stays on PATH under RUSTUP_HOME; only the caches move.
export CARGO_HOME=/cargo

cd /src
version="$(cargo pkgid -p rede)"
version="${version##*#}"
version="${version##*@}"

echo "== cargo build (rede $version, $ARCH)"
REDE_DISTRIBUTION=flatpak cargo build --release --locked -p rede
bin="$CARGO_TARGET_DIR/release/Rede"

echo "== flatpak layout"
build=/target/flatpak/build
repo=/target/flatpak/repo
rm -rf "$build"
flatpak build-init "$build" "$APP_ID" "org.freedesktop.Sdk" "org.freedesktop.Platform" "$FDO_BRANCH"
files="$build/files"
install -D -m 755 "$bin" "$files/bin/rede"
strip --strip-unneeded "$files/bin/rede"
install -D -m 644 packaging/rede/linux/$APP_ID.desktop "$files/share/applications/$APP_ID.desktop"
install -D -m 644 packaging/rede/linux/$APP_ID.metainfo.xml "$files/share/metainfo/$APP_ID.metainfo.xml"
mkdir -p "$files/share/icons"
cp -R packaging/rede/linux/hicolor "$files/share/icons/hicolor"
install -D -m 644 LICENSE-MIT "$files/share/licenses/$APP_ID/LICENSE-MIT"
install -D -m 644 LICENSE-APACHE "$files/share/licenses/$APP_ID/LICENSE-APACHE"
desktop-file-validate "$files/share/applications/$APP_ID.desktop"
appstreamcli validate --no-net --explain "$files/share/metainfo/$APP_ID.metainfo.xml" || echo "(metainfo warnings above are not fatal)"

# Nura runs PipeWire without physical audio sinks alongside PulseAudio.
# Exposing its socket makes cpal prefer a silent loopback. Keep playback on
# the runtime's ALSA pulse plugin, which also works with pipewire-pulse.
# The secret service holds the Audiobookshelf tokens (keyring over zbus).
# MPRIS gives the lock screen and quick settings their media controls.
# ReserveDevice1 is only asked for by bit-perfect mode, which also needs
# /dev/snd; that is left out here (--device=dri, not all), so bit-perfect
# reports the device as unavailable and playback stays on the sound server.
flatpak build-finish "$build" \
  --command=rede \
  --share=network --share=ipc \
  --socket=wayland --socket=fallback-x11 \
  --device=dri \
  --socket=pulseaudio \
  --talk-name=org.freedesktop.secrets \
  --own-name=org.mpris.MediaPlayer2.rede

if ! grep -q '^sockets=.*pulseaudio;' "$build/metadata" || grep -q 'xdg-run/pipewire-0' "$build/metadata"; then
  echo "Rede needs the PulseAudio socket without direct PipeWire access" >&2
  exit 1
fi

echo "== runtime dependency check"
rt="$(flatpak --user info --show-location "org.freedesktop.Platform/$ARCH/$FDO_BRANCH")/files"
# Browser sign-in needs both the outbound portal helper and an exported
# desktop entry that passes the returning URL to Rede.
test -x "$rt/bin/xdg-open"
desktop="$build/export/share/applications/$APP_ID.desktop"
grep -Fx 'MimeType=x-scheme-handler/rede;' "$desktop"
grep -E '^Exec=.*%u' "$desktop"
triple="$(gcc -dumpmachine 2>/dev/null || echo "$ARCH-linux-gnu")"
case "$ARCH" in aarch64) ld="$rt/lib/$triple/ld-linux-aarch64.so.1"; [[ -e "$ld" ]] || ld="$rt/lib/ld-linux-aarch64.so.1" ;;
  x86_64) ld="$rt/lib/$triple/ld-linux-x86-64.so.2"; [[ -e "$ld" ]] || ld="$rt/lib64/ld-linux-x86-64.so.2" ;; esac
echo "NEEDED:"; readelf -d "$files/bin/rede" | awk '/NEEDED/ {gsub(/[\[\]]/,"",$5); print "  " $5}'
missing=0
out="$("$ld" --library-path "$rt/lib/$triple:$rt/lib" --list "$files/bin/rede" 2>&1)" || missing=1
echo "$out" | sed 's/^/  /'
if grep -q 'not found' <<<"$out"; then missing=1; fi
need_glibc="$(objdump -T "$files/bin/rede" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)"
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

echo "== export and bundle"
# The icon validator would run under bwrap, which a rootless container cannot nest.
flatpak build-export --disable-sandbox --arch="$ARCH" "$repo" "$build" "$BRANCH"
bundle="/out/Rede-$version-$ARCH.flatpak"
flatpak build-bundle --arch="$ARCH" --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo "$repo" "$bundle" "$APP_ID" "$BRANCH"
ls -l "$bundle"
echo "built: target/flatpak/$(basename "$bundle")"

#!/usr/bin/env bash
# Builds Ond or Rede as a Flatpak bundle for this machine's architecture inside
# a Debian stable container: on an Apple silicon Mac that is aarch64, which is
# what Phosh phones (PinePhone, Librem 5, postmarketOS devices) run. The
# working tree is mounted read-only, so pending edits are built as they are
# and nothing in it is touched; the bundle lands in target/flatpak/.
#
#   scripts/bundle-flatpak.sh ond            # image if missing, build, bundle
#   scripts/bundle-flatpak.sh rede
#   REBUILD_IMAGE=1 scripts/bundle-flatpak.sh ond
#
# scripts/bundle-ond-flatpak.sh and scripts/bundle-rede-flatpak.sh name the app
# for you. Cargo's target dir and registry live in podman volumes
# (rede-flatpak-target, rede-flatpak-cargo: both apps use them, under the names
# they had when only Rede did), so a rerun after a UI edit recompiles only what
# changed. On macOS the podman client is used if it can reach its machine,
# otherwise the commands run inside the machine over `podman machine ssh`.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="${1:-}"
case "$APP" in
  ond|rede) ;;
  *) echo "usage: $0 ond|rede" >&2; exit 2 ;;
esac
IMAGE="${IMAGE:-localhost/rede-flatpak-builder:trixie}"
MACHINE="${PODMAN_MACHINE:-podman-machine-default}"
FDO_BRANCH="${FDO_BRANCH:-25.08}"
mkdir -p "$ROOT/target/flatpak"

q() { printf '%q' "$1"; }
cmd="set -euo pipefail
cd $(q "$ROOT")
if [[ -n \"${REBUILD_IMAGE:-}\" ]] || ! podman image exists $(q "$IMAGE"); then
  podman build --build-arg FDO_BRANCH=$(q "$FDO_BRANCH") -t $(q "$IMAGE") -f packaging/flatpak/Containerfile packaging/flatpak
fi
podman volume exists rede-flatpak-target || podman volume create rede-flatpak-target >/dev/null
podman volume exists rede-flatpak-cargo || podman volume create rede-flatpak-cargo >/dev/null
podman run --rm \
  -v $(q "$ROOT"):/src:ro \
  -v $(q "$ROOT/target/flatpak"):/out \
  -v rede-flatpak-target:/target \
  -v rede-flatpak-cargo:/cargo \
  -e FDO_BRANCH=$(q "$FDO_BRANCH") \
  -e SOURCE_ROOT=$(q "$ROOT") \
  $(q "$IMAGE") bash /src/packaging/flatpak/build-in-container.sh $APP"

if [[ "$(uname -s)" == Linux ]] || podman info >/dev/null 2>&1; then
  bash -c "$cmd"
else
  podman machine ssh "$MACHINE" "$cmd"
fi

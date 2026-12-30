#!/usr/bin/env bash
# Builds the signed Flatpak repository published on GitHub Pages from the
# current Ond and Rede Flatpak bundles. The signing key must already be in the
# GnuPG home, and FLATPAK_KEY_ID, FLATPAK_SITE_URL and FLATPAK_REPO_URL must
# name its key id, the repository's public URL and its source repository.
set -euo pipefail
out="${1:-}"
shift || true
if [[ -z "$out" || "$#" -eq 0 ]]; then
  echo "usage: $0 <output-dir> <bundle>..." >&2
  exit 2
fi
key="${FLATPAK_KEY_ID:?FLATPAK_KEY_ID is not set}"
site="${FLATPAK_SITE_URL:?FLATPAK_SITE_URL is not set}"
repo="${FLATPAK_REPO_URL:?FLATPAK_REPO_URL is not set}"
homedir="${GNUPGHOME:-$HOME/.gnupg}"
site="${site%/}/"

for bundle in "$@"; do
  if [[ ! -f "$bundle" ]]; then
    echo "no such Flatpak bundle: $bundle" >&2
    exit 1
  fi
done

mkdir -p "$out"
ostree init --mode=archive --repo="$out"
for bundle in "$@"; do
  flatpak build-import-bundle --gpg-sign="$key" --gpg-homedir="$homedir" "$out" "$bundle"
done
flatpak build-update-repo --generate-static-deltas --gpg-sign="$key" --gpg-homedir="$homedir" "$out"

gpg --batch --armor --export "$key" > "$out/ond.gpg"
public="$(gpg --batch --export "$key" | base64 | tr -d '\n')"
cat > "$out/ond.flatpakrepo" <<EOF
[Flatpak Repo]
Title=Ond and Rede
Url=$site
Homepage=$repo
Comment=Music and audiobooks for Linux phones
Description=Ond, a native music player, and Rede, an audiobook player.
GPGKey=$public
EOF
: > "$out/.nojekyll"

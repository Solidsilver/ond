#!/usr/bin/env bash
# Builds Rede's Flatpak bundle into target/flatpak/; see bundle-flatpak.sh.
exec "$(dirname "$0")/bundle-flatpak.sh" rede

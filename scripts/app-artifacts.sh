#!/usr/bin/env bash
# Copy the desktop app's bundles into dist/: app-artifacts.sh windows|macos|linux
# The names start with micmic-desktop so that the install scripts, which look for
# the command line's files by their ending, never pick one of these.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
name="micmic-desktop-v$version"
mkdir -p dist

case "${1:-}" in
  macos) cp target/universal-apple-darwin/release/bundle/dmg/*.dmg "dist/$name-macos-universal.dmg" ;;
  windows) cp target/release/bundle/nsis/*-setup.exe "dist/$name-windows-x64-setup.exe" ;;
  linux)
    cp target/release/bundle/deb/*.deb "dist/$name-linux-x64.deb"
    cp target/release/bundle/appimage/*.AppImage "dist/$name-linux-x64.AppImage"
    ;;
  *)
    echo "usage: $0 windows|macos|linux" >&2
    exit 2
    ;;
esac

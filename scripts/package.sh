#!/usr/bin/env bash
# Package built binaries into dist/: package.sh windows|macos|linux
# Run `cargo build --release --target <triple>` first. Windows needs WiX 5 (`wix`).
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
docs=(README.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE THIRD-PARTY-NOTICES)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p dist

stage() { # name binary
  mkdir -p "$work/$1"
  cp "${docs[@]}" "$2" "$work/$1/"
}

case "${1:-}" in
  windows)
    name="micmic-v$version-windows-x64"
    stage "$name" target/x86_64-pc-windows-msvc/release/micmic.exe
    # VB-Audio allows shipping the VB-CABLE package as it is, inside an installer.
    cable=VBCABLE_Driver_Pack46.zip
    curl -fsSL -o "$work/$name/$cable" "https://download.vb-audio.com/Download_CABLE/$cable"
    echo "bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90  $work/$name/$cable" | sha256sum -c -
    (cd "$work" && 7z a "$name.zip" "$name" >/dev/null)
    cp "$work/$name.zip" dist/
    wix build scripts/micmic.wxs -arch x64 -d "Version=$version" \
      -d "Source=$(cygpath -w "$work/$name")" -pdbtype none -o "dist/$name.msi"
    ;;
  macos)
    name="micmic-v$version-macos"
    mkdir -p "$work/root/usr/local/bin" "$work/$name"
    lipo -create -output "$work/root/usr/local/bin/micmic" \
      target/aarch64-apple-darwin/release/micmic target/x86_64-apple-darwin/release/micmic
    pkgbuild --root "$work/root" --identifier io.github.vzhufk.micmic \
      --version "$version" --install-location / "$work/$name/micmic.pkg"
    cp "${docs[@]}" "$work/$name/"
    hdiutil create -volname micmic -srcfolder "$work/$name" -ov -format UDZO "dist/$name.dmg"
    ;;
  linux)
    name="micmic-v$version-linux-x64"
    bin=target/x86_64-unknown-linux-gnu/release/micmic
    stage "$name" "$bin"
    tar czf "dist/$name.tar.gz" -C "$work" "$name"
    deb="$work/deb"
    install -Dm755 "$bin" "$deb/usr/bin/micmic"
    for f in "${docs[@]}"; do install -Dm644 "$f" "$deb/usr/share/doc/micmic/$f"; done
    mkdir -p "$deb/DEBIAN"
    cat >"$deb/DEBIAN/control" <<EOF
Package: micmic
Version: $version
Architecture: amd64
Maintainer: micmic contributors <noreply@example.org>
Depends: libc6 (>= 2.35), libasound2t64 | libasound2, pulseaudio-utils
Section: sound
Priority: optional
Homepage: https://github.com/vzhufk/micmic
Description: terminal voice tuner and virtual microphone
EOF
    dpkg-deb --build --root-owner-group "$deb" "dist/$name.deb"
    ;;
  *)
    echo "usage: $0 windows|macos|linux" >&2
    exit 2
    ;;
esac

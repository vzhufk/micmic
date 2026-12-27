#!/bin/sh
# Install micmic on macOS or Linux from a GitHub release, after checking its SHA-256
# against the release's SHA256SUMS. The audio driver is a separate step (README).
#
#   curl -fsSL https://raw.githubusercontent.com/vzhufk/micmic/main/scripts/install.sh | sh
#
# MICMIC_VERSION=1.2.0  that release instead of the latest
# MICMIC_DIST=dist      packages and SHA256SUMS from a folder (CI, offline)
set -eu

REPO="https://github.com/vzhufk/micmic"

die() {
  echo "micmic install: $*" >&2
  exit 1
}

# fetch NAME: put that release file into $work.
fetch() {
  if [ -n "${MICMIC_DIST:-}" ]; then
    cp "$MICMIC_DIST/$1" "$work/$1"
  else
    if [ -n "${MICMIC_VERSION:-}" ]; then
      url="$REPO/releases/download/v$MICMIC_VERSION/$1"
    else
      url="$REPO/releases/latest/download/$1"
    fi
    curl -fsSL --proto '=https' -o "$work/$1" "$url" || die "could not download $url"
  fi
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

# get SUFFIX: fetch and verify the release file ending in SUFFIX; its name is in $file.
get() {
  line=$(grep -- "$1\$" "$work/SHA256SUMS" | head -1)
  [ -n "$line" ] || die "this release has no $1 file"
  file=${line##* }
  file=${file#\*}
  fetch "$file"
  [ "$(sha256 "$work/$file")" = "${line%% *}" ] || die "checksum of $file does not match: not installed"
}

install_macos() {
  get -macos.dmg
  mkdir "$work/dmg"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/dmg" "$work/$file"
  echo "Installing micmic to /usr/local/bin (asks for your password)..."
  status=0
  sudo installer -pkg "$work/dmg/micmic.pkg" -target / || status=$?
  hdiutil detach -quiet "$work/dmg"
  [ "$status" = 0 ] || die "the package was not installed"
  if ! ls -d /Library/Audio/Plug-Ins/HAL/BlackHole*.driver >/dev/null 2>&1; then
    echo "The audio driver is still missing. Install it, then restart the Mac:"
    echo "  brew install --cask blackhole-2ch"
  fi
}

install_linux() {
  [ "$(uname -m)" = x86_64 ] || die "releases are x86_64 only; build from source (README)"
  if command -v apt-get >/dev/null 2>&1; then
    get -linux-x64.deb
    chmod 755 "$work"
    echo "Installing micmic and pactl (asks for your password)..."
    sudo apt-get install -y pulseaudio-utils "$work/$file"
  else
    get -linux-x64.tar.gz
    tar xzf "$work/$file" -C "$work"
    mkdir -p "$HOME/.local/bin"
    install -m 755 "$work/${file%.tar.gz}/micmic" "$HOME/.local/bin/micmic"
    echo "Installed to ~/.local/bin/micmic (put that folder on your PATH)."
    command -v pactl >/dev/null 2>&1 ||
      echo "Also install pactl: pulseaudio-utils (Fedora) or libpulse (Arch)."
  fi
}

# Everything runs from main, so a cut-off download does nothing.
main() {
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  fetch SHA256SUMS
  case "$(uname -s)" in
    Darwin) install_macos ;;
    Linux) install_linux ;;
    *) die "this script is for macOS and Linux; on Windows use scripts/install.ps1" ;;
  esac
  echo "Done. Open a new terminal and type: micmic"
}

main

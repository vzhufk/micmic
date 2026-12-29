#!/bin/sh
# Install micmic on macOS or Linux from a GitHub release, after checking its SHA-256
# against the release's SHA256SUMS. The audio driver is a separate step (docs/cli.md).
# Without administrator rights micmic goes to ~/.local/bin, for this account only.
#
#   curl -fsSL https://raw.githubusercontent.com/vzhufk/micmic/main/scripts/install.sh | sh
#
# MICMIC_VERSION=2.0.0  that release instead of the latest
# MICMIC_DIST=dist      packages and SHA256SUMS from a folder (CI, offline)
# MICMIC_USER=1         ~/.local/bin even with administrator rights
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
  line=$(grep -v "micmic-desktop-" "$work/SHA256SUMS" | grep -- "$1\$" | head -1)
  [ -n "$line" ] || die "this release has no $1 file"
  file=${line##* }
  file=${file#\*}
  fetch "$file"
  [ "$(sha256 "$work/$file")" = "${line%% *}" ] || die "checksum of $file does not match: not installed"
}

# into_home BINARY: install it for this account only.
into_home() {
  mkdir -p "$HOME/.local/bin"
  install -m 755 "$1" "$HOME/.local/bin/micmic"
  home_install=1
  echo "Installed to ~/.local/bin/micmic, for this account only (no administrator rights used)."
}

# Say what to type, without pretending ~/.local/bin is on the PATH.
finish() {
  start=micmic
  if [ -n "$home_install" ]; then
    case ":$PATH:" in
      *":$HOME/.local/bin:"*)
        found=$(command -v micmic || true)
        if [ -n "$found" ] && [ "$found" != "$HOME/.local/bin/micmic" ]; then
          echo "Another micmic, $found, comes first on your PATH: remove it, or it is the one that runs."
          start="$HOME/.local/bin/micmic"
        fi
        ;;
      *)
        start="$HOME/.local/bin/micmic"
        # shellcheck disable=SC2016 # the line is for the user's shell to expand
        line='export PATH="$HOME/.local/bin:$PATH"'
        case "${SHELL:-}" in
          */fish) add='fish_add_path ~/.local/bin' ;;
          */zsh) add="echo '$line' >> ~/.zshrc" ;;
          */bash)
            rc=.bashrc
            [ "$(uname -s)" = Darwin ] && rc=.bash_profile
            add="echo '$line' >> ~/$rc"
            ;;
          *) add="echo '$line' >> ~/.profile" ;;
        esac
        echo "$HOME/.local/bin is not on your PATH, so typing just micmic will not find it. To add it:"
        echo "  $add"
        ;;
    esac
  fi
  echo "Done. Open a new terminal and type: $start"
}

is_admin() {
  case " $(id -Gn) " in
    *" admin "*) return 0 ;;
    *) return 1 ;;
  esac
}

install_macos() {
  get -macos.dmg
  mkdir "$work/dmg"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/dmg" "$work/$file"
  cp "$work/dmg/micmic.pkg" "$work/micmic.pkg"
  hdiutil detach -quiet "$work/dmg"
  user=${MICMIC_USER:-}
  if [ -z "$user" ] && ! is_admin; then
    echo "This account is not an administrator."
    user=1
  fi
  if [ -z "$user" ]; then
    echo "Installing micmic to /usr/local/bin (asks for your password; MICMIC_USER=1 avoids it)..."
    sudo installer -pkg "$work/micmic.pkg" -target / || {
      echo "The system install did not work."
      user=1
    }
  fi
  if [ -n "$user" ]; then
    # The same binary, taken out of the package without installing it.
    pkgutil --expand-full "$work/micmic.pkg" "$work/pkg"
    into_home "$work/pkg/Payload/usr/local/bin/micmic"
  fi
  if ! ls -d /Library/Audio/Plug-Ins/HAL/BlackHole*.driver >/dev/null 2>&1; then
    echo "The audio driver is still missing, and installing it needs an administrator."
    echo "Install it, then restart the Mac:"
    echo "  brew install --cask blackhole-2ch"
    echo "No administrator rights? Send IT the paragraph in the docs:"
    echo "  $REPO/blob/main/docs/cli.md#asking-it-for-the-mac-audio-driver"
  fi
}

install_linux() {
  [ "$(uname -m)" = x86_64 ] || die "releases are x86_64 only; build from source (docs/cli.md)"
  if command -v apt-get >/dev/null 2>&1 && [ -z "${MICMIC_USER:-}" ]; then
    get -linux-x64.deb
    chmod 755 "$work"
    echo "Installing micmic and pactl (asks for your password; MICMIC_USER=1 avoids it)..."
    if sudo apt-get install -y pulseaudio-utils "$work/$file"; then
      return
    fi
    echo "The system install did not work."
  fi
  get -linux-x64.tar.gz
  tar xzf "$work/$file" -C "$work"
  into_home "$work/${file%.tar.gz}/micmic"
  command -v pactl >/dev/null 2>&1 ||
    echo "Also needed, from an administrator: pactl (pulseaudio-utils on Debian and Fedora, libpulse on Arch)."
}

# Everything runs from main, so a cut-off download does nothing.
main() {
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  home_install=""
  fetch SHA256SUMS
  case "$(uname -s)" in
    Darwin) install_macos ;;
    Linux) install_linux ;;
    *) die "this script is for macOS and Linux; on Windows use scripts/install.ps1" ;;
  esac
  finish
}

main

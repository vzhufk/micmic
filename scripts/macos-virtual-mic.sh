#!/bin/sh
# Build and install a virtual mic named "MicMic" on macOS, for micmic to play into.
#
# It is BlackHole (https://github.com/ExistentialAudio/BlackHole, GPL-3.0), built from
# source with a different name. BlackHole is a separate program: this script downloads
# and builds it on your machine; micmic does not include it.
#
# Needs Xcode (the full app, not only the command line tools) and an admin password.
# The driver is signed ad hoc, so it is for this Mac only.
#
#   scripts/macos-virtual-mic.sh install     build, install, restart Core Audio
#   scripts/macos-virtual-mic.sh uninstall   remove it, restart Core Audio
#
# Restarting Core Audio cuts sound in every app for a second or two.
set -eu

TAG="v0.7.1"
NAME="MicMic"
BUNDLE_ID="audio.micmic.MicMic"
CHANNELS=2
HAL="/Library/Audio/Plug-Ins/HAL"
DEST="$HAL/$NAME.driver"

restart_audio() {
  echo "Restarting Core Audio (sound stops for a moment)..."
  sudo killall -9 coreaudiod || true
}

uninstall() {
  if [ ! -e "$DEST" ]; then
    echo "$NAME is not installed."
    exit 0
  fi
  sudo rm -rf "$DEST"
  restart_audio
  echo "Removed $NAME."
}

install() {
  if ! xcodebuild -version >/dev/null 2>&1; then
    echo "xcodebuild not found or Xcode not selected. Install Xcode from the App Store, then run:" >&2
    echo "  sudo xcode-select -s /Applications/Xcode.app" >&2
    exit 1
  fi
  command -v git >/dev/null || { echo "git is needed" >&2; exit 1; }

  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  echo "Downloading BlackHole $TAG..."
  git clone --quiet --depth 1 --branch "$TAG" https://github.com/ExistentialAudio/BlackHole.git "$work/src"

  echo "Building $NAME..."
  (
    cd "$work/src"
    # shellcheck disable=SC2016 # xcodebuild expands $GCC_PREPROCESSOR_DEFINITIONS itself.
    xcodebuild \
      -project BlackHole.xcodeproj \
      -configuration Release \
      CONFIGURATION_BUILD_DIR="$work/build" \
      PRODUCT_BUNDLE_IDENTIFIER="$BUNDLE_ID" \
      CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM= \
      GCC_PREPROCESSOR_DEFINITIONS='$GCC_PREPROCESSOR_DEFINITIONS
        kDriver_Name=\"'"$NAME"'\"
        kDevice_Name=\"'"$NAME"'\"
        kPlugIn_BundleID=\"'"$BUNDLE_ID"'\"
        kPlugIn_Icon=\"BlackHole.icns\"
        kNumber_Of_Channels='"$CHANNELS" \
      >"$work/build.log" 2>&1 || { tail -30 "$work/build.log" >&2; echo "Build failed; log above." >&2; exit 1; }
  )
  built=$(find "$work/build" -maxdepth 1 -name '*.driver' | head -1)
  [ -n "$built" ] || { echo "No driver bundle was built." >&2; exit 1; }
  codesign --force --deep --sign - "$built"

  echo "Installing to $DEST (asks for your password)..."
  sudo mkdir -p "$HAL"
  sudo rm -rf "$DEST"
  sudo cp -R "$built" "$DEST"
  sudo chown -R root:wheel "$DEST"
  restart_audio
  sleep 2
  if system_profiler SPAudioDataType 2>/dev/null | grep -q "$NAME"; then
    echo "Done: \"$NAME\" is an audio device now. micmic plays to it when the output is Automatic;"
    echo "in Zoom, Meet or Teams pick \"$NAME\" as the microphone."
  else
    echo "Installed, but macOS does not list \"$NAME\" yet. Log out and in, or restart the Mac." >&2
  fi
}

case "${1:-}" in
  install) install ;;
  uninstall) uninstall ;;
  *) echo "usage: $0 install|uninstall" >&2; exit 2 ;;
esac

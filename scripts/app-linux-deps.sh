#!/bin/sh
# What building the desktop app needs on Ubuntu (CI).
set -eu
sudo apt-get update
sudo apt-get install -y libasound2-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev \
  librsvg2-dev libxdo-dev libssl-dev build-essential file

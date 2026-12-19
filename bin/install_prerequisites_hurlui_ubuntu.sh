#!/bin/bash
set -Eeuo pipefail

# Native GPUI build dependencies. The Hurl CLI is only needed at runtime.
echo "----- install Hurl UI prerequisite packages -----"
sudo apt-get update
sudo DEBIAN_FRONTEND=noninteractive apt-get -y install \
    build-essential \
    curl \
    pkg-config \
    libfontconfig1-dev \
    libwayland-dev \
    libxcb1-dev \
    libxkbcommon-dev \
    libxkbcommon-x11-dev

# Ubuntu 22.04 splits the X11 cursors out of the base Adwaita package.
sudo DEBIAN_FRONTEND=noninteractive apt-get -y satisfy \
    'adwaita-icon-theme-full | adwaita-icon-theme (>= 43) | dmz-cursor-theme'

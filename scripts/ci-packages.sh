#!/usr/bin/env bash
# What a fresh Arch Linux container needs to build Reef and to run its tests; both CIs call it.
set -euo pipefail
pacman -Syu --noconfirm --needed \
    base-devel git rust pkgconf wayland libxkbcommon fontconfig freetype2 mpv \
    ffmpeg poppler imagemagick libheif libjxl librsvg libarchive 7zip exiv2 python libqalculate jq expac \
    ttf-jetbrains-mono-nerd noto-fonts desktop-file-utils

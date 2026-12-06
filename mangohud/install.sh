#!/usr/bin/env bash
set -e

echo "Installing MangoHud..."
if command -v apt-get >/dev/null 2>&1; then
    sudo apt-get update && sudo apt-get install -y mangohud
elif command -v dnf >/dev/null 2>&1; then
    sudo dnf install -y mangohud
elif command -v pacman >/dev/null 2>&1; then
    sudo pacman -S --noconfirm mangohud
else
    echo "Please install mangohud using your distro's package manager."
fi

mkdir -p ~/.config/MangoHud
cp "$(dirname "$0")/MangoHud.conf" ~/.config/MangoHud/MangoHud.conf
echo "GameLap MangoHud config installed! Launch games with: mangohud %command%"

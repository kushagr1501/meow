#!/bin/sh
# Puts Meow into the home folder and into the app menu. No root needed. Run it again to update.
set -e
here="$(cd "$(dirname "$0")" && pwd)"
to="$HOME/.local/share/meow"
# In the packed version everything lies next to this file, in the source it is where cargo puts it.
from="$here"
[ -e "$from/meow" ] || from="$here/../target/release"
[ -e "$from/meow" ] || { echo "Build Meow first: cargo build --release"; exit 1; }
mkdir -p "$to" "$HOME/.local/share/applications" "$HOME/.local/bin"
cp "$from/meow" "$to/meow.new" && chmod +x "$to/meow.new" && mv -f "$to/meow.new" "$to/meow"
cp "$here/icon.png" "$to/icon.png"
if [ -d "$from/voice" ]; then
  mkdir -p "$to/voice"
  cp "$from"/voice/* "$to/voice/"
fi
[ -e "$to/voice/encoder.int8.onnx" ] || echo "Typing works. For voice, the speech files are still missing in $to/voice"
command -v parec >/dev/null || command -v arecord >/dev/null || echo "For voice, a recording tool is missing: sudo apt install pulseaudio-utils"
ln -sf "$to/meow" "$HOME/.local/bin/meow"
printf '[Desktop Entry]\nType=Application\nName=Meow\nComment=Ask Meow to do things on this computer\nExec="%s"\nIcon=%s\nCategories=Utility;\n' "$to/meow" "$to/icon.png" > "$HOME/.local/share/applications/meow.desktop"
for p in ffmpeg xclip; do command -v $p >/dev/null || echo "Not installed: $p (for $([ $p = ffmpeg ] && echo recording the screen || echo copying screenshots))"; done
command -v claude >/dev/null || [ -x "$HOME/.local/bin/claude" ] || echo "Claude Code is needed as well. After installing it, run: claude auth login"
echo "Meow is in your app menu now."

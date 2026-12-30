#!/bin/sh
# Puts Meow into the home folder and into the app menu. No root needed. Run it again to update.
# With --voice it also fetches the speech files (about 690 MB).
set -e
here="$(cd "$(dirname "$0")" && pwd)"
to="$HOME/.local/share/meow"
# In the packed version everything lies next to this file. In the source it is built first.
from="$here"
if [ ! -e "$from/meow" ]; then
  from="$here/../target/release"
  cargo="$(command -v cargo || echo "$HOME/.cargo/bin/cargo")"
  [ -x "$cargo" ] || { echo "Meow is built with Rust, which is not on this computer. Get it from https://rustup.rs and run this again."; exit 1; }
  echo "Building Meow. The first time takes a few minutes."
  "$cargo" build --release --locked --manifest-path "$here/../Cargo.toml" --target-dir "$here/../target"
fi
mkdir -p "$to" "$HOME/.local/share/applications" "$HOME/.local/bin"
cp "$from/meow" "$to/meow.new" && chmod +x "$to/meow.new" && mv -f "$to/meow.new" "$to/meow"
cp "$here/icon.png" "$to/icon.png"
if [ -d "$from/voice" ]; then
  mkdir -p "$to/voice"
  cp "$from"/voice/* "$to/voice/"
fi
command -v parec >/dev/null || command -v arecord >/dev/null || echo "For voice, a recording tool is missing: sudo apt install pulseaudio-utils"
ln -sf "$to/meow" "$HOME/.local/bin/meow"
printf '[Desktop Entry]\nType=Application\nName=Meow\nComment=Ask Meow to do things on this computer\nExec="%s"\nIcon=%s\nCategories=Utility;\n' "$to/meow" "$to/icon.png" > "$HOME/.local/share/applications/meow.desktop"
# On Wayland, GNOME only tells an extension which windows are open. GNOME reads new ones when you log in.
ext="meow@kushagr1501.github.io"
relogin=
if command -v gnome-shell >/dev/null && [ -d "$here/extension" ]; then
  at="$HOME/.local/share/gnome-shell/extensions/$ext"
  for f in metadata.json extension.js; do cmp -s "$here/extension/$f" "$at/$f" || relogin=1; done
  mkdir -p "$at"
  cp "$here/extension/metadata.json" "$here/extension/extension.js" "$at/"
  on="$(gsettings get org.gnome.shell enabled-extensions 2>/dev/null || true)"
  case "$on" in
    *"'$ext'"*) ;;
    *"['"*) gsettings set org.gnome.shell enabled-extensions "${on%]}, '$ext']" || true ;;
    *) gsettings set org.gnome.shell enabled-extensions "['$ext']" || true ;;
  esac
fi
for p in ffmpeg xclip; do command -v $p >/dev/null || echo "Not installed: $p (for $([ $p = ffmpeg ] && echo recording the screen || echo copying screenshots))"; done
command -v claude >/dev/null || [ -x "$HOME/.local/bin/claude" ] || {
  echo "Claude Code is still missing. Get it with: curl -fsSL https://claude.ai/install.sh | bash"
  echo "Then sign in with: claude auth login"
}
if [ "$1" = --voice ] && [ -e "$here/../scripts/get-voice.sh" ]; then
  sh "$here/../scripts/get-voice.sh" "$to/voice" || echo "The speech files are not complete. Run this again with --voice to go on."
fi
[ -e "$to/voice/encoder.int8.onnx" ] || echo "Typing works. To talk to Meow as well, run this again with --voice."
echo "Meow is in your app menu now."
[ -z "$relogin" ] || [ "$XDG_SESSION_TYPE" = x11 ] || echo "Log out and in once before you open it, so that GNOME loads Meow's extension."

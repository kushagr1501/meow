#!/bin/sh
# Makes Meow.app and puts it into Applications, or into that of your home if you may not write there. No root needed.
# Run it again to update.
# It has to be an app: macOS gives its permissions (to click, to see, to hear) to apps.
set -e
here="$(cd "$(dirname "$0")" && pwd)"
from="$here/../target/release"
cargo="$(command -v cargo || echo "$HOME/.cargo/bin/cargo")"
if [ -x "$cargo" ]; then
  echo "Building Meow. The first time takes a minute or two."
  "$cargo" build --release --locked --manifest-path "$here/../Cargo.toml"
fi
[ -e "$from/meow" ] || { echo "Meow is built with Rust, which is not on this Mac. Get it from https://rustup.rs and run this again."; exit 1; }
id="io.github.kushagr1501.meow"
old="$HOME/Applications/Meow.app"
app="/Applications/Meow.app"
[ -w /Applications ] || app="$old"
data="$HOME/Library/Application Support/Meow"
new="$(mktemp -d)"
trap 'rm -rf "$new"' EXIT
mkdir -p "$new/Meow.app/Contents/MacOS" "$new/Meow.app/Contents/Resources" "$new/icon.iconset" "$(dirname "$app")" "$data"
cp "$from/meow" "$new/Meow.app/Contents/MacOS/meow"
cp "$here/../scripts/get-voice.sh" "$new/Meow.app/Contents/Resources/get-voice.sh" # For the first steps.

# Pixel art stays sharp when each pixel becomes a whole number of pixels.
for s in 16 32 128 256 512; do
  sips -z $s $s "$here/../linux/icon.png" --out "$new/icon.iconset/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) "$here/../linux/icon.png" --out "$new/icon.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$new/icon.iconset" -o "$new/Meow.app/Contents/Resources/Meow.icns"

cat > "$new/Meow.app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$id</string>
<key>CFBundleName</key><string>Meow</string>
<key>CFBundleExecutable</key><string>meow</string>
<key>CFBundleIconFile</key><string>Meow</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>LSUIElement</key><true/>
<key>NSHighResolutionCapable</key><true/>
<key>NSMicrophoneUsageDescription</key><string>Meow listens while you hold the shortcut or turn the microphone on. Your voice never leaves this Mac.</string>
</dict></plist>
PLIST

# Signed for this Mac only.
codesign --force --sign - --identifier "$id" "$new/Meow.app"
hash() { codesign -dvvv "$1" 2>&1 | sed -n 's/^CDHash=//p'; }
[ -d "$app" ] || [ ! -d "$old" ] || was="$old"
was="${was:-$app}"
if [ -d "$was" ] && [ "$(hash "$was")" != "$(hash "$new/Meow.app")" ]; then
  # macOS remembers its permissions for exactly the program that asked. The old ones would look switched on, and do nothing.
  for p in Accessibility ScreenCapture; do tccutil reset $p "$id" >/dev/null 2>&1 || true; done
  echo "This is a new version, so macOS wants its permissions again. Meow shows you how."
fi
for a in "$old" "$app"; do
  if [ -d "$a" ]; then "$a/Contents/MacOS/meow" --exit || true; rm -rf "$a"; fi
done
mv "$new/Meow.app" "$app"

if [ -d "$from/voice" ] && [ ! -e "$data/voice/encoder.int8.onnx" ]; then
  mkdir -p "$data/voice"
  # On the same disk this takes no extra room.
  cp -c "$from"/voice/* "$data/voice/" 2>/dev/null || cp "$from"/voice/* "$data/voice/"
fi
PATH="$PATH:/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin"
command -v ffmpeg >/dev/null || echo "Optional, for recording the screen: brew install ffmpeg"
echo "Meow is in $app. It opens now and takes you through the rest."
open "$app"

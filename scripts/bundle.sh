#!/usr/bin/env bash
# Builds Kern.app: release binary, Info.plist, icon and an ad-hoc signature.
# Notarization needs an Apple developer identity and credentials, which this script does not
# have; ad-hoc signing is enough to run it locally.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release

app=target/Kern.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/kern-terminal "$app/Contents/MacOS/kern"

cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Kern</string>
  <key>CFBundleDisplayName</key><string>Kern</string>
  <key>CFBundleIdentifier</key><string>dev.kern.terminal</string>
  <key>CFBundleExecutable</key><string>kern</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>CFBundleIconFile</key><string>kern</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

# One 1024px render, resized by sips into the iconset iconutil wants.
iconset=$(mktemp -d)/kern.iconset
mkdir -p "$iconset"
python3 scripts/icon.py 1024 "$iconset/icon_512x512@2x.png" >/dev/null
for size in 16 32 128 256 512; do
  sips -z $size $size "$iconset/icon_512x512@2x.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z $double $double "$iconset/icon_512x512@2x.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/kern.icns"

codesign --force --sign - "$app"
echo "built $app"

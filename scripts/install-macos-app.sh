#!/bin/zsh
# Sestaví release a nainstaluje "Elektrikářův mokrý sen.app" do /Applications.
# Spusť znovu po každé změně kódu, aby se aplikace aktualizovala.
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
APP="/Applications/Elektrikářův mokrý sen.app"
cd "$REPO"

cargo build --release -p ems-app

# ikona
python3 scripts/make_icon.py assets/icon.png >/dev/null
TMP="$(mktemp -d)"
SET="$TMP/icon.iconset"
mkdir -p "$SET"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/icon.png --out "$SET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) assets/icon.png --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$SET" -o "$TMP/AppIcon.icns"

# balíček
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/ems-app "$APP/Contents/MacOS/ems-app-bin"
cp "$TMP/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"

# spouštěč: pracovní složka = repo (kvůli examples/ukazka.ron)
cat > "$APP/Contents/MacOS/ems" <<SH
#!/bin/zsh
cd "$REPO" 2>/dev/null || cd "\$HOME"
exec "\$(dirname "\$0")/ems-app-bin" "\$@"
SH
chmod +x "$APP/Contents/MacOS/ems"

cat > "$APP/Contents/Info.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Elektrikářův mokrý sen</string>
  <key>CFBundleDisplayName</key><string>Elektrikářův mokrý sen</string>
  <key>CFBundleIdentifier</key><string>cz.local.elektrikaruv-mokry-sen</string>
  <key>CFBundleVersion</key><string>0.1.0</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleExecutable</key><string>ems</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PL

rm -rf "$TMP"
touch "$APP"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$APP" 2>/dev/null || true
echo "Nainstalováno: $APP"

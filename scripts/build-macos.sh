#!/usr/bin/env bash
# Construit FastRead.app (binaire universel Apple Silicon + Intel) et les archives
# dist/FastRead-macos.zip et dist/FastRead-macos.dmg.
# À lancer sur un Mac (ou un runner macOS) avec Rust installé.
set -euo pipefail

cd "$(dirname "$0")/.."

APP_NAME="FastRead"
BIN_NAME="fastread"
BUNDLE_ID="io.gitlab.rustyreader.fastread"
VERSION="$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -n1)"
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"

rustup target add aarch64-apple-darwin x86_64-apple-darwin

cargo build --release --locked --target aarch64-apple-darwin
cargo build --release --locked --target x86_64-apple-darwin

DIST="dist"
APP="$DIST/$APP_NAME.app"
rm -rf "$DIST"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

# Binaire universel
lipo -create \
  "target/aarch64-apple-darwin/release/$BIN_NAME" \
  "target/x86_64-apple-darwin/release/$BIN_NAME" \
  -output "$APP/Contents/MacOS/$BIN_NAME"

# Icône .icns à partir de assets/icon.png
ICONSET="$DIST/AppIcon.iconset"
mkdir -p "$ICONSET"
for size in 16 32 128 256 512; do
  sips -z $size $size assets/icon.png --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z $double $double assets/icon.png --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$ICONSET"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$APP_NAME</string>
  <key>CFBundleDisplayName</key><string>$APP_NAME</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleExecutable</key><string>$BIN_NAME</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleDevelopmentRegion</key><string>fr</string>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.education</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# Signature ad hoc (obligatoire pour lancer un binaire arm64 ; pas de certificat Apple)
codesign --force --deep --sign - "$APP"

ditto -c -k --keepParent "$APP" "$DIST/$APP_NAME-macos.zip"
# hdiutil échoue parfois sur les runners CI ("Resource busy") : quelques essais
for attempt in 1 2 3 4 5; do
  if hdiutil create -volname "$APP_NAME" -srcfolder "$APP" -ov -format UDZO "$DIST/$APP_NAME-macos.dmg" >/dev/null; then
    break
  fi
  if [ "$attempt" = 5 ]; then exit 1; fi
  sleep 5
done

echo "OK : $APP, $DIST/$APP_NAME-macos.zip, $DIST/$APP_NAME-macos.dmg"

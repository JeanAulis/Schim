#!/usr/bin/env bash
# 用法: scripts/package-macos.sh <版本号> [二进制路径] [输出目录]
set -euo pipefail

VERSION="${1:?用法: package-macos.sh <version> [binary] [outdir]}"
BIN="${2:-target/release/schim-app}"
OUT="${3:-dist}"
APP="$OUT/Schim.app"

ARCH=$(lipo -archs "$BIN")
[[ "$ARCH" == *" "* ]] && ARCH=universal
DMG="Schim-$VERSION-macos-$ARCH.dmg"

rm -rf "$APP" "$OUT/dmg"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$OUT/dmg"
cp "$BIN" "$APP/Contents/MacOS/schim-app"
chmod +x "$APP/Contents/MacOS/schim-app"
if [[ -f assets/icons/Schim.icns ]]; then
  cp assets/icons/Schim.icns "$APP/Contents/Resources/"
fi

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>io.github.jeanaulis.schim</string>
  <key>CFBundleName</key><string>Schim</string>
  <key>CFBundleExecutable</key><string>schim-app</string>
  <key>CFBundleIconFile</key><string>Schim</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>15.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSScreenCaptureUsageDescription</key><string>Schim needs Screen Recording permission to capture screenshots and record video.</string>
  <key>NSMicrophoneUsageDescription</key><string>Schim uses the microphone optionally when recording screen audio.</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist"

# 没有证书时做 ad-hoc 签名（SIGN_IDENTITY 为空即 "-"）
if [[ -n "${SIGN_KEYCHAIN:-}" ]]; then
  codesign --force --keychain "$SIGN_KEYCHAIN" --sign "${SIGN_IDENTITY:?指定钥匙串时必须提供签名身份}" "$APP"
else
  codesign --force --sign "${SIGN_IDENTITY:--}" "$APP"
fi
codesign --verify --strict "$APP"

cp -R "$APP" "$OUT/dmg/"
ln -s /Applications "$OUT/dmg/Applications"
hdiutil create -volname Schim -srcfolder "$OUT/dmg" -ov -format UDZO "$OUT/$DMG"
(cd "$OUT" && shasum -a 256 "$DMG" > SHA256SUMS.txt)
echo "OK: $OUT/$DMG"

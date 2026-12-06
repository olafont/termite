#!/bin/sh
# Builds "Termite.app" and optionally installs it.
#   scripts/bundle.sh             -> target/Termite.app
#   scripts/bundle.sh --install   -> also copies it to /Applications
#   scripts/bundle.sh --notarize  -> also has Apple notarize it, so other Macs open it without a
#                                    warning (needs the Developer ID certificate and a notarytool
#                                    profile in the keychain: NOTARY_PROFILE, default "rustytext";
#                                    make one with `xcrun notarytool store-credentials`)
#
# Signing: with a "Developer ID Application" certificate in your keychain, the app is signed
# with it (hardened runtime, timestamp); without one it is signed ad hoc, which only this Mac
# trusts. To choose a certificate, or to force ad hoc:
#   CODESIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)" scripts/bundle.sh
#   CODESIGN_IDENTITY=- scripts/bundle.sh
set -e
cd "$(dirname "$0")/.."

NAME="Termite"
APP="target/$NAME.app"
INSTALL=0
NOTARIZE=0
while [ $# -gt 0 ]; do
    case "$1" in
        --install) INSTALL=1 ;;
        --notarize) NOTARIZE=1 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

cargo build --release
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
# The program is named after the app: macOS builds the application menu from the process
# name ("Quit Termite").
cp target/release/termite "$APP/Contents/MacOS/$NAME"
# The licences travel with the app: MIT for Termite, the OFL for the fonts inside it.
cp LICENSE "$APP/Contents/Resources/LICENSE"
cp assets/fonts/OFL.txt "$APP/Contents/Resources/OFL.txt"

# assets/icon.png (1024px) -> AppIcon.icns with every size macOS asks for.
ICONSET=target/AppIcon.iconset
rm -rf "$ICONSET" && mkdir -p "$ICONSET"
for size in 16 32 128 256 512; do
    sips -z $size $size assets/icon.png --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) assets/icon.png --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$NAME</string>
    <key>CFBundleDisplayName</key><string>$NAME</string>
    <key>CFBundleIdentifier</key><string>local.termite</string>
    <key>CFBundleExecutable</key><string>$NAME</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSHumanReadableCopyright</key><string>MIT License. IBM Plex fonts under the SIL Open Font License 1.1.</string>
</dict>
</plist>
PLIST

# Sign: with the Developer ID certificate if there is one, ad hoc otherwise.
if [ -z "${CODESIGN_IDENTITY+set}" ]; then
    CODESIGN_IDENTITY=$(security find-identity -v -p codesigning 2>/dev/null \
        | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -1)
fi
if [ -n "$CODESIGN_IDENTITY" ] && [ "$CODESIGN_IDENTITY" != "-" ]; then
    codesign --force --options runtime --timestamp --sign "$CODESIGN_IDENTITY" "$APP"
    echo "Signed with your Developer ID certificate"
else
    codesign --force --sign - "$APP"
    echo "Signed ad hoc (no Developer ID Application certificate in the keychain)"
    if [ "$NOTARIZE" = 1 ]; then
        echo "--notarize needs a Developer ID Application certificate" >&2
        exit 1
    fi
fi
codesign --verify --strict "$APP"

if [ "$NOTARIZE" = 1 ]; then
    # Apple checks a zip of the app; the ticket it issues is then stapled to the app itself, so
    # that it opens without a warning even on a Mac that is offline.
    ZIP="target/$NAME-notarize.zip"
    ditto -c -k --keepParent "$APP" "$ZIP"
    xcrun notarytool submit "$ZIP" --keychain-profile "${NOTARY_PROFILE:-rustytext}" --wait
    rm -f "$ZIP"
    xcrun stapler staple "$APP"
    echo "Notarized $APP"
fi
echo "Built $APP"

if [ "$INSTALL" = 1 ]; then
    rm -rf "/Applications/$NAME.app"
    cp -R "$APP" /Applications/
    echo "Installed /Applications/$NAME.app"
fi

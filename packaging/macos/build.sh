#!/bin/bash
# Build dist/Coterminal.app (Apple Silicon + Intel) and dist/Coterminal-<version>-macos-universal.dmg.
# The app is ad-hoc signed, not notarized.
set -euo pipefail
cd "$(dirname "$0")/../.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export MACOSX_DEPLOYMENT_TARGET=11.0

for target in aarch64-apple-darwin x86_64-apple-darwin; do
    rustup target add "$target" >/dev/null
    cargo build --release --target "$target"
done

app=dist/Coterminal.app
dmg="dist/Coterminal-$version-macos-universal.dmg"
rm -rf dist
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/coterminal" \
    target/aarch64-apple-darwin/release/coterminal \
    target/x86_64-apple-darwin/release/coterminal
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
cp packaging/macos/Coterminal.icns "$app/Contents/Resources/Coterminal.icns"
codesign --force --deep --sign - "$app"

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
cp -R "$app" "$staging/"
ln -s /Applications "$staging/Applications"
hdiutil create -volname Coterminal -srcfolder "$staging" -ov -format UDZO "$dmg" >/dev/null

echo "$dmg"

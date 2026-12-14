#!/usr/bin/env bash
# Builds Snapr.app for one macOS target and zips it.
# Usage: scripts/package-macos.sh <rust-target> <arch-label>   e.g. aarch64-apple-darwin arm64
set -euo pipefail
target="$1"
label="$2"
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
version="$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="snapr"))')"

export MACOSX_DEPLOYMENT_TARGET=13.0
rustup target add "$target"
cargo build --release --locked -p snapr --target "$target"

out="dist/$label"
app="$out/Snapr.app"
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "target/$target/release/snapr" "$app/Contents/MacOS/snapr"
sed "s/__VERSION__/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"
cp LICENSE "$app/Contents/Resources/LICENSE.txt"
cp assets/icon/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"

# Not signed with a Developer ID: an ad-hoc signature keeps the bundle intact
# so macOS can remember the Screen Recording permission between launches.
codesign --force --deep --sign - "$app"

zip_name="Snapr-$version-macos-$label.zip"
(cd "$out" && ditto -c -k --keepParent Snapr.app "../$zip_name")
echo "dist/$zip_name"

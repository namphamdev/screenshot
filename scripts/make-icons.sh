#!/usr/bin/env bash
# Renders assets/icon/snapr.svg into the PNG, .icns (macOS) and .ico (Windows) app icons.
# Needs macOS (sips, iconutil) and Google Chrome for the SVG rasterization.
# Usage: scripts/make-icons.sh
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root/assets/icon"

chrome="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cat > "$work/page.html" <<EOF
<!DOCTYPE html><html><body style="margin:0;background:transparent">
<img src="file://$PWD/snapr.svg" width="1024" height="1024" style="display:block">
</body></html>
EOF

"$chrome" --headless=new --disable-gpu --hide-scrollbars --allow-file-access-from-files \
  --default-background-color=00000000 --force-device-scale-factor=1 \
  --window-size=1024,1024 --screenshot="$work/1024.png" "file://$work/page.html" >/dev/null 2>&1
cp "$work/1024.png" snapr-1024.png

# macOS .icns
set_dir="$work/AppIcon.iconset"
mkdir -p "$set_dir"
for s in 16 32 128 256 512; do
  sips -z "$s" "$s" snapr-1024.png --out "$set_dir/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z "$d" "$d" snapr-1024.png --out "$set_dir/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$set_dir" -o AppIcon.icns

# Windows .ico (PNG-compressed entries, Vista+)
for s in 16 24 32 48 64 128 256; do
  sips -z "$s" "$s" snapr-1024.png --out "$work/ico-$s.png" >/dev/null
done
python3 - "$work" <<'PY'
import struct, sys, pathlib
work = pathlib.Path(sys.argv[1])
sizes = [16, 24, 32, 48, 64, 128, 256]
blobs = [(work / f"ico-{s}.png").read_bytes() for s in sizes]
out = bytearray(struct.pack("<HHH", 0, 1, len(sizes)))
offset = 6 + 16 * len(sizes)
for s, b in zip(sizes, blobs):
    dim = 0 if s == 256 else s
    out += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(b), offset)
    offset += len(b)
for b in blobs:
    out += b
pathlib.Path("snapr.ico").write_bytes(out)
PY

echo "assets/icon: snapr-1024.png AppIcon.icns snapr.ico"

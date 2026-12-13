#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="Runlet"
BUNDLE_DIR="$ROOT_DIR/dist/${APP_NAME}.app"
CONTENTS_DIR="$BUNDLE_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

export PATH="$HOME/.cargo/bin:$PATH"

echo "[1/4] Building release binary..."
cd "$ROOT_DIR"
cargo build --release

echo "[2/4] Creating ${APP_NAME}.app bundle structure..."
rm -rf "$BUNDLE_DIR"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"
cp "$ROOT_DIR/target/release/runlet" "$MACOS_DIR/runlet"
chmod +x "$MACOS_DIR/runlet"

echo "[3/4] Generating macOS AppIcon.icns..."
ICONSET_DIR="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$ICONSET_DIR"

python3 - "$ICONSET_DIR" <<'PY'
import os, struct, zlib, sys

out_dir = sys.argv[1]

def write_png(path, size):
    w = h = size
    rows = []
    cx = cy = size / 2.0
    r_outer = size * 0.44
    for y in range(h):
        row = bytearray([0])
        for x in range(w):
            # Rounded squircle background (#1E1F22 -> #2B2D30 gradient) with Android green + Flutter cyan play glyph
            dx = abs(x - cx) / r_outer
            dy = abs(y - cy) / r_outer
            squircle = dx**4 + dy**4
            if squircle > 1.0:
                row.extend((0, 0, 0, 0))
                continue
            t = y / max(1, h - 1)
            r = int(30 + 16 * t)
            g = int(33 + 18 * t)
            b = int(42 + 22 * t)
            a = 255
            # Subtle border
            if squircle > 0.86:
                r, g, b = 64, 185, 247
            # Play triangle in center
            nx = (x - cx) / (size * 0.24)
            ny = (y - cy) / (size * 0.26)
            if -0.7 <= nx <= 0.95 and abs(ny) <= (0.95 - nx) * 0.62:
                # Top half Flutter cyan, bottom half Android green
                if ny < 0:
                    r, g, b = 64, 185, 247
                else:
                    r, g, b = 61, 220, 132
            row.extend((r, g, b, a))
        rows.append(bytes(row))
    raw = b"".join(rows)
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xffffffff)
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)

for sz in [16, 32, 128, 256, 512]:
    write_png(os.path.join(out_dir, f"icon_{sz}x{sz}.png"), sz)
    write_png(os.path.join(out_dir, f"icon_{sz}x{sz}@2x.png"), sz * 2)
PY

if command -v iconutil >/dev/null 2>&1; then
    iconutil -c icns "$ICONSET_DIR" -o "$RESOURCES_DIR/AppIcon.icns" || true
fi
rm -rf "$(dirname "$ICONSET_DIR")"

cat > "$CONTENTS_DIR/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Runlet</string>
    <key>CFBundleDisplayName</key>
    <string>Runlet</string>
    <key>CFBundleIdentifier</key>
    <string>com.runlet.runner</string>
    <key>CFBundleVersion</key>
    <string>0.1.0</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundleExecutable</key>
    <string>runlet</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST

echo "[4/4] Linking CLI command..."
mkdir -p "$HOME/.cargo/bin"
ln -sf "$MACOS_DIR/runlet" "$HOME/.cargo/bin/runlet"

echo ""
echo "✓ Built: $BUNDLE_DIR"
echo "✓ CLI linked: $HOME/.cargo/bin/runlet"
echo "  Binary size: $(du -sh "$MACOS_DIR/runlet" | awk '{print $1}')"
echo "  Tip: copy to /Applications with:"
echo "    cp -R \"$BUNDLE_DIR\" /Applications/"

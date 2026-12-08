#!/bin/zsh
# Compila Mover paginas Cortadas 2027 como binario universal (Apple Silicon
# + Intel), monta el bundle .app con su icono y lo firma ad-hoc.
set -euo pipefail

cd "$(dirname "$0")"

APP="Mover paginas Cortadas 2027.app"
CONT="$APP/Contents"
BIN="mover_paginas_2027"

echo "==> Compilando aarch64-apple-darwin (Apple Silicon)"
cargo build --release --target aarch64-apple-darwin

echo "==> Compilando x86_64-apple-darwin (Intel)"
cargo build --release --target x86_64-apple-darwin

echo "==> Creando binario universal con lipo"
mkdir -p build
lipo -create \
  "target/aarch64-apple-darwin/release/$BIN" \
  "target/x86_64-apple-darwin/release/$BIN" \
  -output "build/$BIN"

echo "==> Montando $APP"
rm -rf "$APP"
mkdir -p "$CONT/MacOS" "$CONT/Resources"
cp "build/$BIN" "$CONT/MacOS/Mover paginas Cortadas 2027"
cp icono.icns "$CONT/Resources/icono.icns"

cat > "$CONT/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDisplayName</key>
	<string>Mover paginas Cortadas 2027</string>
	<key>CFBundleExecutable</key>
	<string>Mover paginas Cortadas 2027</string>
	<key>CFBundleIconFile</key>
	<string>icono.icns</string>
	<key>CFBundleIdentifier</key>
	<string>com.japr.MoverPaginasCortadas2027</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>Mover paginas Cortadas 2027</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>2.0.0</string>
	<key>LSMinimumSystemVersion</key>
	<string>11.0</string>
	<key>NSHighResolutionCapable</key>
	<true/>
</dict>
</plist>
PLIST

echo "==> Firmando ad-hoc"
# En volúmenes externos los extended attributes rompen codesign.
xattr -cr "$APP"
codesign --force --sign - "$APP"

echo ""
echo "Listo: $APP"
lipo -archs "$CONT/MacOS/Mover paginas Cortadas 2027"

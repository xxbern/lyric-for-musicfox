#!/usr/bin/env bash
set -euo pipefail

: "${VERSION:?}" "${MUSICFOX_TAG:?}"
lyric="lyric-for-musicfox-$VERSION-windows-x86_64"
player="musicfox-$MUSICFOX_TAG-udp-lyric-windows-x86_64"
mkdir -p target/dist
cp target/package/{lyric-for-musicfox,musicfox}.exe target/dist/
cp README.md LICENSE target/package/
cd target/package
zip -q -9 -X -MM ../dist/"$lyric.zip" lyric-for-musicfox.exe README.md LICENSE
zip -q -9 -X -MM ../dist/"$player.zip" musicfox.exe LICENSE-musicfox
zip -q -9 -X -MM ../dist/"$lyric-bundle.zip" lyric-for-musicfox.exe musicfox.exe README.md LICENSE LICENSE-musicfox
cd ../dist
sha256sum "$lyric.zip" "$lyric-bundle.zip" lyric-for-musicfox.exe > SHA256SUMS-lyric.txt
sha256sum "$player.zip" musicfox.exe > SHA256SUMS-musicfox.txt

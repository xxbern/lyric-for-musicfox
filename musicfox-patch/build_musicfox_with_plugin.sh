#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tag=${MUSICFOX_TAG:-v5.4.0}
repo="$here/go-musicfox"
out="$here/../target/musicfox"
url=https://github.com/go-musicfox/go-musicfox.git

if [[ ! -d "$repo" ]]; then
    timeout 120 git -c http.lowSpeedLimit=1 -c http.lowSpeedTime=15 clone \
        --depth 1 --branch "$tag" "$url" "$repo"
elif ! git -C "$repo" rev-parse --verify --quiet "refs/tags/$tag^{commit}" >/dev/null; then
    timeout 120 git -C "$repo" -c http.lowSpeedLimit=1 -c http.lowSpeedTime=15 fetch \
        --depth 1 "$url" "refs/tags/$tag:refs/tags/$tag"
fi

# Build from the tag, never from (or into) the user's working tree.
mkdir -p "$out"
work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/musicfox.XXXXXXXX")
if command -v trash-put >/dev/null; then
    trap 'trash-put "$work"' EXIT
fi
git -C "$repo" archive "refs/tags/$tag" | tar -x -C "$work"
cd "$work"
git apply "$here/lyric_udp.patch"
cp "$here/lyric_udp.go" internal/ui/

GOOS=windows GOARCH=amd64 CGO_ENABLED=1 CC=${CC:-x86_64-w64-mingw32-gcc} \
    go build -mod=vendor -trimpath -buildvcs=false \
    -ldflags "-s -w -X github.com/go-musicfox/go-musicfox/internal/types.AppVersion=$tag" \
    -o "$out/musicfox.exe" ./cmd/musicfox.go
cp LICENSE "$out/LICENSE-musicfox"
if [[ -n ${GITHUB_OUTPUT:-} ]]; then
    echo "version=$tag" >> "$GITHUB_OUTPUT"
fi
printf 'go-musicfox %s: %s/musicfox.exe\n' "$tag" "$out"

#!/usr/bin/env bash
# The two packages CI builds, built here: an AppImage for Linux and a single
# executable for Windows, each checked by its self-test before it counts as done.
#
#   packaging/build-local.sh              appimage, then windows, then verify
#   packaging/build-local.sh appimage     dist/multi-viewer-<version>-x86_64.AppImage
#   packaging/build-local.sh windows      dist/multi-viewer-<version>-windows-x86_64.zip
#   packaging/build-local.sh verify       the AppImage's self-test in containers of
#                                         the oldest and a current distribution, the
#                                         Windows executable's under wine
#
# The AppImage is built inside the same manylinux_2_28 container CI uses, so it
# holds the glibc 2.28 floor and the host's libraries cannot get into it; see
# packaging/appimage/build.sh. The Windows executable is cross-compiled with
# cargo-xwin; see packaging/windows/build-cross.sh for what that needs.
#
# The container's caches live in the repository (.appimage-tools/, .cargo-home/)
# so repeated runs reuse them, like CI's caches. The container builds with Rust
# $RUST_VERSION (the workspace's rust-version) and shares target/ with host
# builds, so each build reuses what it can and rebuilds the workspace's own
# crates for its compiler afterwards.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

container="${CONTAINER_CMD:-}"
if [ -z "$container" ]; then
    for candidate in podman docker; do
        command -v "$candidate" >/dev/null 2>&1 && { container="$candidate"; break; }
    done
fi

appimage() {
    [ -n "$container" ] || { echo "error: no podman or docker for the manylinux build" >&2; exit 1; }
    "$container" run --rm -v "$PWD:/io" -w /io \
        -e APPIMAGE_TOOLS=/io/.appimage-tools \
        -e CARGO_HOME=/io/.cargo-home \
        quay.io/pypa/manylinux_2_28_x86_64 bash packaging/appimage/build.sh dist
}

windows() {
    bash packaging/windows/build-cross.sh dist
}

verify() {
    local image exe
    if [ -n "$container" ]; then
        image="$(ls -t dist/multi-viewer-*-x86_64.AppImage 2>/dev/null | head -1 || true)"
        if [ -n "$image" ]; then
            chmod +x "$image"
            # The oldest distribution it claims and a current one, as CI's
            # appimage:run job does. No FUSE in a container, so it extracts itself.
            for distro in almalinux:8 ubuntu:24.04; do
                echo "-- $(basename "$image") on $distro"
                "$container" run --rm -v "$PWD:/io" -w /io -e APPIMAGE_EXTRACT_AND_RUN=1 \
                    "$distro" bash -c \
                    "chmod +x dist/*.AppImage && dist/$(basename "$image") --self-test testdata/generated" | tail -1
            done
        fi
    fi
    exe="target/x86_64-pc-windows-msvc/release/multi-viewer.exe"
    if [ -f "$exe" ] && [ "${NO_WINE:-}" != 1 ]; then
        echo "-- $(basename "$exe") under wine"
        wine="${WINE:-$(command -v wine 2>/dev/null || command -v wine64 2>/dev/null ||
            ls -1 /usr/bin/wine64-* 2>/dev/null | head -1 || true)}"
        [ -n "$wine" ] || { echo "error: no wine found (set NO_WINE=1 to skip)" >&2; exit 1; }
        WINEDEBUG=-all WINEDLLOVERRIDES="mscoree=,mshtml=" \
            "$wine" "$exe" --self-test testdata/generated | tail -1
    fi
}

case "${1:-all}" in
    appimage) appimage ;;
    windows)  windows ;;
    verify)   verify ;;
    all)      appimage; windows; verify ;;
    *)        sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//' ; exit 2 ;;
esac

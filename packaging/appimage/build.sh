#!/usr/bin/env bash
# multi-viewer as an AppImage, built and checked inside manylinux_2_28 (AlmaLinux 8,
# glibc 2.28), so that it starts on RHEL 8 and everything newer.
#
# The executable links only glibc and the C++ runtime (plotcore's C++, through
# plotcore-sys). winit and glow open X11, Wayland, xkbcommon and GL at run time.
# Those belong to the host, so the image carries the executable, its desktop entry and
# its icon. gcc-toolset links against the host's libstdc++, plus a static archive for
# anything newer, so check_floor below holds the C++ runtime to RHEL 8's as well.
#
# Usage (from the repository's root; packaging/build-local.sh runs it like this too):
#   docker run --rm -v "$PWD:/io" -w /io quay.io/pypa/manylinux_2_28_x86_64 \
#       bash packaging/appimage/build.sh dist

set -euo pipefail

if [ "$#" -ne 1 ]; then
    echo "usage: $0 <output-dir>" >&2
    exit 2
fi
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
mkdir -p "$1"
outdir="$(cd "$1" && pwd)"
version="$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml")"
rust_version="${RUST_VERSION:-$(sed -n '/^\[workspace\.package\]/,/^\[/s/^rust-version = "\(.*\)"$/\1/p' "$root/Cargo.toml")}"
tools="${APPIMAGE_TOOLS:-${XDG_CACHE_HOME:-$HOME/.cache}/multi-viewer/appimage-tools}"

# --- pinned tools ----------------------------------------------------------
# The same pins as plotcore's packaging/appimage/common.sh. Pinning the runtime stops
# appimagetool from fetching an unpinned one. This runtime is static and mounts
# through FUSE 2, which is the FUSE that RHEL 8 has.
RUSTUP_URL="https://static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init"
RUSTUP_SHA256="20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c"
APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
RUNTIME_URL="https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64"
RUNTIME_SHA256="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"

# appimagetool is itself an AppImage, and a container has no FUSE. This is also the
# fallback a user without FUSE gets, so the self-test below exercises it.
export APPIMAGE_EXTRACT_AND_RUN=1

fetch() {
    local url="$1" sha="$2" dest="$3"
    mkdir -p "$(dirname "$dest")"
    if [ -f "$dest" ] && echo "$sha  $dest" | sha256sum --check --status; then
        echo "  cached: $(basename "$dest")"
        return
    fi
    echo "  fetching: $(basename "$dest")"
    curl -sSL --fail --retry 3 --retry-delay 5 -o "$dest.tmp" "$url"
    if ! echo "$sha  $dest.tmp" | sha256sum --check --status; then
        echo "error: checksum mismatch for $url" >&2
        echo "  expected $sha" >&2
        echo "  got      $(sha256sum "$dest.tmp" | cut -d' ' -f1)" >&2
        rm -f "$dest.tmp"
        exit 1
    fi
    mv "$dest.tmp" "$dest"
    chmod +x "$dest"
}

# check_floor <glibc> <glibcxx> <cxxabi> <elf>...: no symbol version above the floor.
check_floor() {
    local floor_glibc="$1" floor_glibcxx="$2" floor_cxxabi="$3" status=0 file prefix floor need
    shift 3
    for file in "$@"; do
        for prefix in GLIBC GLIBCXX CXXABI; do
            case "$prefix" in
                GLIBC) floor="$floor_glibc" ;;
                GLIBCXX) floor="$floor_glibcxx" ;;
                CXXABI) floor="$floor_cxxabi" ;;
            esac
            need="$(objdump -T "$file" | grep -oE "\b${prefix}_[0-9]+(\.[0-9]+)+" \
                | sed "s/^${prefix}_//" | sort -uV | tail -1 || true)"
            [ -n "$need" ] || continue
            echo "  $(basename "$file"): ${prefix}_$need (floor $floor)"
            if [ "$(printf '%s\n%s\n' "$need" "$floor" | sort -V | tail -1)" != "$floor" ]; then
                echo "error: $file needs ${prefix}_$need, above the floor of $floor" >&2
                status=1
            fi
        done
    done
    return "$status"
}

echo "multi-viewer $version -> AppImage (Rust $rust_version)"

# --- toolchain -------------------------------------------------------------
# manylinux has no Rust: install the workspace's rust-version.
if ! command -v cargo >/dev/null; then
    fetch "$RUSTUP_URL" "$RUSTUP_SHA256" "$tools/rustup-init"
    "$tools/rustup-init" -y -q --no-modify-path --profile minimal \
        --default-toolchain "$rust_version"
    export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
fi
fetch "$APPIMAGETOOL_URL" "$APPIMAGETOOL_SHA256" "$tools/appimagetool"
fetch "$RUNTIME_URL" "$RUNTIME_SHA256" "$tools/runtime-x86_64"

# --- build -----------------------------------------------------------------
(cd "$root" && cargo build --release --locked -p multi-viewer)
binary="$root/target/release/multi-viewer"

# --- AppDir ----------------------------------------------------------------
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
appdir="$work/multi-viewer.AppDir"

install -Dm 755 "$binary" "$appdir/usr/bin/multi-viewer"
strip "$appdir/usr/bin/multi-viewer"
cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
APPDIR="$(dirname "$(readlink -f "$0")")"
exec "$APPDIR/usr/bin/multi-viewer" "$@"
EOF
chmod 755 "$appdir/AppRun"

desktop="$root/packaging/appimage/multi-viewer.desktop"
install -Dm 644 "$desktop" "$appdir/usr/share/applications/multi-viewer.desktop"
ln -s usr/share/applications/multi-viewer.desktop "$appdir/multi-viewer.desktop"
install -Dm 644 "$root/packaging/multi-viewer.png" \
    "$appdir/usr/share/icons/hicolor/256x256/apps/multi-viewer.png"
install -Dm 644 "$root/packaging/multi-viewer.svg" \
    "$appdir/usr/share/icons/hicolor/scalable/apps/multi-viewer.svg"
install -m 644 "$root/packaging/multi-viewer.png" "$appdir/multi-viewer.png"
cp "$root/packaging/multi-viewer.png" "$appdir/.DirIcon"

for text in LICENSE THIRD-PARTY-LICENSES.txt; do
    install -Dm 644 "$root/$text" "$appdir/usr/share/doc/multi-viewer/$text"
done

# --- checks on what goes in ------------------------------------------------
echo "-- the RHEL 8 floor: glibc 2.28, libstdc++ of GCC 8"
check_floor 2.28 3.4.25 1.3.11 "$appdir/usr/bin/multi-viewer"

echo "-- it links nothing beyond glibc and the C++ runtime"
unexpected="$(objdump -p "$appdir/usr/bin/multi-viewer" | awk '/NEEDED/ {print $2}' \
    | grep -vE '^(libc|libm|libdl|libpthread|librt|ld-linux-x86-64|libstdc\+\+|libgcc_s)\.so' \
    || true)"
if [ -n "$unexpected" ]; then
    echo "error: the executable needs libraries the image does not carry:" >&2
    echo "$unexpected" >&2
    exit 1
fi

# --- pack ------------------------------------------------------------------
image="$outdir/multi-viewer-$version-x86_64.AppImage"
rm -f "$image"
# --no-appstream: there is no AppStream metadata. The .desktop file is still checked.
ARCH=x86_64 "$tools/appimagetool" --runtime-file "$tools/runtime-x86_64" --no-appstream \
    "$appdir" "$image"
chmod +x "$image"
echo "wrote $image ($(du -h "$image" | cut -f1))"

echo "-- the image runs its self-test"
"$image" --self-test "$root/testdata/generated" | tail -1

#!/usr/bin/env bash
# multi-viewer for Windows: the same single, self-contained executable that
# packaging/windows/build.ps1 builds on a Windows runner, cross-compiled on Linux.
#
# cargo-xwin brings what the MSVC target lacks on a Linux host: it fetches the C
# and C++ runtime and the Windows SDK headers and import libraries from
# Microsoft's public distribution into a cache (~/.cache/xwin, or XWIN_CACHE_DIR)
# and points the compiler, the archiver and the linker at them. The flags are
# build.ps1's: +crt-static links the C runtime into the executable, and cc reads
# the same flag and compiles plotcore's C++ with /MT to match, so the executable
# needs only DLLs every Windows has and no Visual C++ redistributable.
# opengl32.dll stays delay-loaded, so the executable starts even where there is
# no OpenGL, as on Windows Server Core, which is what lets the self-test run
# there. The linker is rust-lld, which takes the same arguments as link.exe.
#
# Needs: rustup with the workspace's rust-version and the target installed
# (rustup target add x86_64-pc-windows-msvc), cargo-xwin (cargo install
# cargo-xwin), clang's clang-cl and llvm-rc (plotcore's C++ and the executable's
# resources), and wine to run the self-test (set NO_WINE=1 to skip that). The
# self-test runs scripts only where there is a Python with numpy: unpack the
# embeddable one of python.org and set WINEPATH to its folder (Z:\...).
#
# Usage (from the repository's root):
#   packaging/windows/build-cross.sh <output-dir>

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
target=x86_64-pc-windows-msvc

need() {
    if ! command -v "$1" >/dev/null 2>&1; then
        echo "error: $1 is missing. $2" >&2
        exit 1
    fi
}
need clang-cl "cargo-xwin points the cc crate at it for the msvc target."
need llvm-rc "rustc assembles the executable's resources with it."
if ! cargo xwin --version >/dev/null 2>&1; then
    echo "error: cargo-xwin is missing. Install it with: cargo install cargo-xwin" >&2
    exit 1
fi
# The workspace's rust-version is a minimum ("1.95") while an installed toolchain
# carries the full name ("1.95.0"); build with the first installed one it names.
toolchain="$rust_version"
if command -v rustup >/dev/null 2>&1; then
    toolchain="$(rustup toolchain list 2>/dev/null |
        awk -v v="$rust_version" '$1 == v || index($1, v ".") == 1 { print $1; exit }')"
    toolchain="${toolchain:-$rust_version}"
    if ! rustup target list --installed --toolchain "$toolchain" 2>/dev/null |
        grep -qx "$target"; then
        echo "error: the target $target is not installed for Rust $toolchain." >&2
        echo "  rustup toolchain install $toolchain" >&2
        echo "  rustup target add $target --toolchain $toolchain" >&2
        exit 1
    fi
fi

echo "multi-viewer $version -> $outdir (cross, Rust $toolchain)"

# The same flags as build.ps1, but through the per-target variable: build
# scripts and proc macros, which run on the host, keep the host's flags, and the
# Linux artifacts in the same target directory stay untouched. The paths of this machine,
# which panics name and which have the user's name in them, are remapped.
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
export "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=-C target-feature=+crt-static -C link-arg=/DELAYLOAD:opengl32.dll -C link-arg=delayimp.lib --remap-path-prefix=$root=/multi-viewer --remap-path-prefix=$cargo_home=/cargo"

(cd "$root" && cargo +$toolchain xwin build --release --locked --target "$target" \
    -p multi-viewer --bin multi-viewer)
exe="$root/target/$target/release/multi-viewer.exe"

# --- checks on what goes in ---------------------------------------------------
# The DLLs it imports at start; the delay-loaded ones appear apart and are not
# loaded until the first GL call. A C runtime DLL among the start-up imports
# would be missing on a fresh Windows, and opengl32 there would mean the
# delay-loading was lost. The check mirrors build.ps1's use of dumpbin.
echo "-- what it imports"
if ! command -v llvm-readobj >/dev/null 2>&1; then
    echo "  llvm-readobj is missing, skipping the import check" >&2
else
    # The Import blocks at the top level are the start-up imports; the nested
    # ones belong to the DelayImport block and are only loaded at the first call.
    mapfile -t imports < <(llvm-readobj --coff-imports "$exe" |
        awk '/^Import \{/{ getline; sub(/.*Name: */, ""); print }')
    mapfile -t delay < <(llvm-readobj --coff-imports "$exe" |
        awk '/^DelayImport \{/{ getline; sub(/.*Name: */, ""); print }')
    [ "${#imports[@]}" -gt 0 ] || { echo "error: no imports found in $exe" >&2; exit 1; }
    status=0
    for dll in "${imports[@]}"; do
        # Same verdicts as build.ps1: a C runtime DLL here is a mistake, API sets
        # and system DLLs are what the static build is meant to import.
        case "$dll" in
            vcruntime*.dll|msvcp*.dll|concrt*.dll|vccorlib*.dll|ucrtbase.dll|api-ms-win-crt-*)
                echo "  $dll  a C runtime DLL; +crt-static should have linked it in" >&2
                status=1 ;;
            opengl32.dll)
                echo "  $dll  at start; it should be delay-loaded" >&2
                status=1 ;;
            api-ms-*|ext-ms-*)
                echo "  $dll  API set" ;;
            *)
                echo "  $dll  Windows" ;;
        esac
    done
    for dll in "${delay[@]:-}"; do
        [ -n "$dll" ] && echo "  $dll  delay-loaded"
    done
    [ "$status" -eq 0 ] || { echo "error: the executable imports what a fresh Windows lacks" >&2; exit 1; }
fi

echo "-- it does not say where it was built"
if grep -qaF -e "$HOME" "$exe"; then
    echo "error: $exe has paths under $HOME in it:" >&2
    strings -n 6 "$exe" | grep -F -e "$HOME" | cut -c1-160 | sort -u | head -5 >&2
    exit 1
fi

# --- the self-test ------------------------------------------------------------
# The same test build.ps1 runs, under wine: it opens the test files and checks
# the plots headless, so no display and no GPU are involved. The first run
# creates the wine prefix and takes a few minutes more.
if [ "${NO_WINE:-}" = 1 ]; then
    echo "-- self-test skipped (NO_WINE=1)"
else
    wine="${WINE:-$(command -v wine 2>/dev/null || command -v wine64 2>/dev/null ||
        ls -1 /usr/bin/wine64-* 2>/dev/null | head -1 || true)}"
    if [ -z "$wine" ]; then
        echo "error: no wine found to run the self-test (set NO_WINE=1 to skip)" >&2
        exit 1
    fi
    echo "-- it runs its self-test under $wine"
    WINEDEBUG=-all WINEDLLOVERRIDES="mscoree=,mshtml=" \
        "$wine" "$exe" --self-test "$root/testdata/generated" | tail -1
fi

# --- package ------------------------------------------------------------------
# The executable as it is: it needs nothing beside it, and has its licences in it
# (--licenses).
packaged="$outdir/multi-viewer-$version.exe"
install -m 755 "$exe" "$packaged"
echo "wrote $packaged ($(du -h "$packaged" | cut -f1))"

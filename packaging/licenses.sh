#!/usr/bin/env bash
# THIRD-PARTY-LICENSES.txt: the licences of everything in the executables that is not
# multi-viewer's own. The viewer has the file in it (multi-viewer --licenses), because the
# Windows release is the executable alone. Run it again whenever Cargo.lock changes.
#
# Needs cargo-about (cargo install --locked cargo-about --features cli), and the toolchain of
# the workspace's rust-version with its documentation. What is accepted is in
# packaging/about.toml. packaging/appimage/RUNTIME-LICENSES.txt is for the runtime that
# packaging/appimage/build.sh pins, and changes with it.
#
# Usage: packaging/licenses.sh

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
out="THIRD-PARTY-LICENSES.txt"
about="${CARGO_ABOUT:-cargo-about}"
assets="crates/viewer/assets"
rule="================================================================================"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
rust_version="$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml)"
sysroot="$(rustc "+$rust_version" --print sysroot)"

"$about" generate --locked --fail -c packaging/about.toml -m crates/viewer/Cargo.toml \
    packaging/about.hbs -o "$work/crates.txt"

# What cargo-about has no eye for: notices, and parts of a crate under a licence that its
# Cargo.toml does not name. <crate> <file> is looked up in the version that Cargo.lock has.
of() {
    cargo metadata --format-version 1 --locked | python3 -Ic 'import json, pathlib, sys
crate, file = sys.argv[1:]
found = [p for p in json.load(sys.stdin)["packages"] if p["name"] == crate]
print(pathlib.Path(found[0]["manifest_path"]).parent / file)' "$1" "$2"
}

# SQLite is in the public domain, and says so at the top of its source.
sed -n '/disclaims copyright/,/taking more than/{s/^\*\* \{0,1\}//p;/taking more than/q}' \
    "$(of libsqlite3-sys sqlite3/sqlite3.c)" > "$work/sqlite.txt"
[ -s "$work/sqlite.txt" ] || { echo "error: SQLite says something else of itself now" >&2; exit 1; }

section() { # <title> <file>
    printf '%s\n%s\n\n' "$rule" "$1"
    cat "$2"
    printf '\n'
}

{
    echo "multi-viewer is under the BSD 3-Clause License, see LICENSE. It contains the"
    echo "following fonts, icons and libraries, under the licences given with each."
    echo
    section "IBM Plex Sans, IBM Plex Sans Condensed and IBM Plex Mono (https://github.com/IBM/plex)" "$assets/fonts/OFL.txt"
    section "Icons of @carbon/icons and colours of @carbon/charts and @carbon/themes (https://github.com/carbon-design-system), some icons mirrored, turned or in part" "$assets/icons/LICENSE"
    section "The Python syntax of Sublime Text's Packages (https://github.com/sublimehq/Packages), changed" "$assets/syntax/LICENSE"
    section "Hack (https://github.com/source-foundry/Hack)" "$(of epaint_default_fonts fonts/Hack-Regular.txt)"
    section "Apache Arrow and Parquet (https://github.com/apache/arrow-rs), their notice" "$(of parquet NOTICE.txt)"
    section "Parts of hdf5-pure that follow HDF5 (https://github.com/HDFGroup/hdf5)" "$(of hdf5-pure LICENSE-HDF5)"
    section "Parts of hdf5-pure that follow zfp (https://github.com/LLNL/zfp)" "$(of hdf5-pure LICENSE-ZFP)"
    section "SQLite (https://sqlite.org), in the public domain" "$work/sqlite.txt"
    section "Parts of dpi that follow libm" "$(of dpi LICENSE-LIBM-MIT)"
    section "Parts of parking that follow the Rust standard library" "$(of parking LICENSE-THIRD-PARTY)"
    section "The Rust standard library and the libraries in it (https://github.com/rust-lang/rust), Copyright (c) The Rust Project Contributors, MIT or Apache-2.0" "$sysroot/share/doc/cargo/LICENSE-MIT"
    section "Wayland protocols of KDE (https://invent.kde.org/libraries/plasma-wayland-protocols), Linux only: blur.xml and server-decoration.xml, LGPL-2.1-or-later" \
        "$(of wayland-protocols-plasma plasma-wayland-protocols/LICENSES/LGPL-2.1-or-later.txt)"
    section "The AppImage's runtime, in the AppImage only" packaging/appimage/RUNTIME-LICENSES.txt
    cat "$work/crates.txt"
} | tr -d '\r' | sed 's/[[:space:]]*$//' | cat -s > "$out"

# The Apache licence wants a NOTICE passed on: a new one is to be added above.
cargo metadata --format-version 1 --locked | python3 -Ic 'import json, pathlib, re, sys
words = lambda text: re.sub(r"\W+", " ", text)
have = words(pathlib.Path(sys.argv[1]).read_text())
missing = [str(f) for p in json.load(sys.stdin)["packages"]
           for f in pathlib.Path(p["manifest_path"]).parent.glob("NOTICE*")
           if p["source"] and f.stem == "NOTICE" and words(f.read_text()).strip() not in have]
sys.exit("error: not in the list:\n" + "\n".join(missing) if missing else 0)' "$out"
echo "wrote $out ($(du -h "$out" | cut -f1))"

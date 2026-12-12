#!/bin/sh
# Download public sample files into testdata/external/ (gitignored). See testdata/README.md
# for sources and licences. Files are pinned to a commit and checked against SHA-256 sums
# recorded on the first download (testdata/external.sha256).
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/testdata/external"
sums="$root/testdata/external.sha256"
mkdir -p "$out"

# CSS Electronics api-examples (MIT licence): CANedge MF4 logs and DBC files.
css=https://raw.githubusercontent.com/CSS-Electronics/api-examples/4fbd1198ef077dd84359497b69165f036dae7c1a/examples
files="
css/LOG/17BD1DB7/00000170.MF4 $css/data-processing/LOG/17BD1DB7/00000006/00000170.MF4
css/LOG/2F6913DB/00000001.MF4 $css/data-processing/LOG/2F6913DB/00000004/00000001.MF4
css/LOG/94C49784/00000002.MF4 $css/data-processing/LOG/94C49784/00000005/00000002.MF4
css/LOG/94C49784/00000017-6099D010.MF4 $css/data-processing/LOG/94C49784/00000005/00000017-6099D010.MF4
css/LOG/958D2219/00002081.MF4 $css/data-processing/LOG/958D2219/00002501/00002081.MF4
css/LOG/958D2219/00002082.MF4 $css/data-processing/LOG/958D2219/00002501/00002082.MF4
css/LOG/FCBF0606/00000001-60B621D9.MF4 $css/data-processing/LOG/FCBF0606/00003482/00000001-60B621D9.MF4
css/fw-01-09/00000001.MF4 $css/other/sample-data/fw-01-09/00000001.MF4
css/fw-01-09/sample.dbc $css/other/sample-data/fw-01-09/sample.dbc
css/dbc/CSS-Electronics-SAE-J1939-DEMO.dbc $css/data-processing/dbc_files/CSS-Electronics-SAE-J1939-DEMO.dbc
css/dbc/tp_j1939.dbc $css/data-processing/dbc_files/tp_j1939.dbc
css/dbc/tp_nmea.dbc $css/data-processing/dbc_files/tp_nmea.dbc
css/dbc/tp_uds.dbc $css/data-processing/dbc_files/tp_uds.dbc
"

echo "$files" | while read -r name url; do
    [ -n "$name" ] || continue
    dest="$out/$name"
    if [ -s "$dest" ]; then
        continue
    fi
    mkdir -p "$(dirname "$dest")"
    echo "fetching $name"
    curl -fsSL --max-filesize 100000000 -o "$dest.part" "$url"
    mv "$dest.part" "$dest"
done

# Record sums the first time; afterwards, verify them.
cd "$out"
if [ -f "$sums" ]; then
    sha256sum --quiet -c "$sums"
    echo "all files match $sums"
else
    find . -type f ! -name '*.part' | sort | xargs sha256sum > "$sums"
    echo "recorded sums in $sums"
fi

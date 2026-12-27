#!/bin/sh
# A colour chart in 18 kinds of file, through the viewer and the reference movies, against the official values.
# Needs: cargo build --release, ffmpeg, python3, node. Usage: tests/color.sh NEW_FOLDER
set -e
cd "$(dirname "$0")/.."; W="$1"; [ ! -e "$W" ] || { echo "$W already exists"; exit 1; }
VCM="${VCM:-$PWD/target/release/vcm}"; PY="${PY:-python3}"; A2="Rec.1886 Rec.709 - Display | ACES 2.0 - SDR 100 nits (Rec.709)"; A1="Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video"
mkdir -p "$W"; "$PY" tests/color_chart.py make "$W" > "$W/say.txt"
set --; while IFS= read -r l; do set -- "$@" --color "$W/media/$l"; done < "$W/say.txt"
"$VCM" prep "$W/chart.edl" --media "$W/media" --fps 24 --size 1280x720 "$@" --out "$W/a2" > "$W/a2.log" &
"$VCM" prep "$W/chart.edl" --media "$W/media" --fps 24 --size 1280x720 "$@" --view "$A1" --out "$W/a1" > "$W/a1.log"; wait
"$PY" tests/color_chart.py check "$W" "$W/a2/Prep/v001/chart_v001_REF_clean.mp4" "$A2"
"$PY" tests/color_chart.py check "$W" "$W/a1/Prep/v001/chart_v001_REF_clean.mp4" "$A1"
"$VCM" export "$W/chart.edl" --media "$W/media" --fps 24 --size 1280x720 "$@" --view "$A1" --codec h264,prores --out "$W/movies" > "$W/movies.log"
for x in mp4 mov; do "$PY" tests/color_chart.py check "$W" "$W/movies/Exports/v001/chart_v001_stringout.$x" "$A1"; done
"$PY" tests/color_chart.py shots "$W" "$W/movies/Exports/v001/shots" "$A1"
# The same chart for After Effects, with the short and the full config; a space outside the short list has to be named.
"$VCM" ae "$W/chart.edl" --media "$W/media" --fps 24 --size 1280x720 "$@" --view "$A1" --out "$W/ae" > "$W/ae.log"
"$VCM" ae "$W/chart.edl" --media "$W/media" --fps 24 --size 1280x720 "$@" --view "$A1" --show-all --out "$W/ae" >> "$W/ae.log"
node tests/ae_color.js "$W/chart.json" "$A1" "$W"/ae/AfterEffects/v001/*_build.jsx "$W"/ae/AfterEffects/v002/*_build.jsx
if "$VCM" ae "$W/chart.edl" --media "$W/media" --fps 24 --size 1280x720 "$@" --color "$W/media/H_dwg.mov=Linear D-Gamut" --out "$W/no" > /dev/null 2> "$W/no.log"; then echo "built with a space that is not in the short list"; exit 1; fi
grep -q 'Show all.*H_dwg.*Linear D-Gamut' "$W/no.log"; [ ! -e "$W/no" ]
[ -z "$VCM_KIT" ] && VCM_CHART="$W" cargo test -q --release -p vcm-core --test color -- --ignored --nocapture | grep "viewer chart" || [ -n "$VCM_KIT" ]
echo "colour good: $W"

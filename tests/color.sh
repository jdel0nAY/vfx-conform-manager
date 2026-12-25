#!/bin/sh
# A colour chart in 18 kinds of file, through the viewer and the reference movies, against the official values.
# Needs: cargo build --release, ffmpeg, python3. Usage: tests/color.sh NEW_FOLDER
set -e
cd "$(dirname "$0")/.."; W="$1"; [ ! -e "$W" ] || { echo "$W already exists"; exit 1; }
VCM="$PWD/target/release/vcm"; A2="Rec.1886 Rec.709 - Display | ACES 2.0 - SDR 100 nits (Rec.709)"; A1="Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video"
mkdir -p "$W"; python3 tests/color_chart.py make "$W" > "$W/say.txt"
set --; while IFS= read -r l; do set -- "$@" --color "$W/media/$l"; done < "$W/say.txt"
"$VCM" prep "$W/chart.edl" --media "$W/media" --fps 24 --size 640x360 "$@" --out "$W/a2" > "$W/a2.log" &
"$VCM" prep "$W/chart.edl" --media "$W/media" --fps 24 --size 640x360 "$@" --view "$A1" --out "$W/a1" > "$W/a1.log"; wait
python3 tests/color_chart.py check "$W" "$W/a2/Prep/v001/chart_v001_REF_clean.mp4" "$A2"
python3 tests/color_chart.py check "$W" "$W/a1/Prep/v001/chart_v001_REF_clean.mp4" "$A1"
VCM_CHART="$W" cargo test -q --release -p vcm-core --test color -- --ignored --nocapture | grep "viewer chart"
echo "colour good: $W"

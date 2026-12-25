#!/bin/sh
# Made-up footage in, every frame of every output checked against tests/truth.json.
# Needs: cargo build --release, ffmpeg, python3, node. Usage: tests/end_to_end.sh [WORK_FOLDER]
set -e
cd "$(dirname "$0")/.."
VCM="$PWD/target/release/vcm"; W="${1:-$(mktemp -d)}"
[ -z "$(ls -A "$W" 2>/dev/null)" ] || { echo "$W is not empty"; exit 1; }
mkdir -p "$W"; cp tests/truth.edl "$W/"; python3 tests/make_media.py "$W/media"
"$VCM" prep "$W/truth.edl" --media "$W/media" --fps 24 --size 640x360 --out "$W/out" > "$W/prep.log"
P="$W/out/Prep/v001"
python3 tests/check_movie.py "$P/truth_v001_REF_clean.mp4"
python3 tests/check_movie.py "$P/truth_v001_REF_data.mp4" 26
"$VCM" ae "$W/truth.edl" --media "$W/media" --ref "$P/truth_v001_REF_clean.mp4" --out "$W/ae1" > "$W/ae.log"
grep -q "5 of 5 cuts on the frame" "$W/ae.log"; grep -q "6 of 6 linked shots look like the movie" "$W/ae.log"
"$VCM" ae "$P/truth_v001.xml" --media "$W/media" --out "$W/ae2" > /dev/null
"$VCM" ae "$P/truth_v001_V1.edl" --media "$W/media" --fps 24 --size 640x360 --out "$W/ae3" > /dev/null
for n in 1 2 3; do node tests/ae_stand_in.js "$W"/ae$n/AfterEffects/v001/*_build.jsx; done
# Two edits in one script: the first is the one that opens, both have their reference.
cp "$W/truth.edl" "$W/second.edl"; cp "$P/truth_v001_REF_clean.mp4" "$W/truth_ref.mp4"; cp "$W/truth_ref.mp4" "$W/second_ref.mp4"
"$VCM" ae "$W/truth.edl" "$W/second.edl" --media "$W/media" --ref "$W/second_ref.mp4" --ref "$W/truth_ref.mp4" --out "$W/ae4" > "$W/ae4.log"
[ "$(grep -c "5 of 5 cuts on the frame" "$W/ae4.log")" = 2 ]
node tests/ae_stand_in.js "$W"/ae4/AfterEffects/v001/*_build.jsx 2
VCM_TRUTH="$W" cargo test -q --release -p vcm-core --test screen -- --ignored --nocapture | grep "viewer:"
echo "all good: $W"

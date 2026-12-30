#!/bin/sh
# Made-up footage in, every frame of every output checked against tests/truth.json.
# Needs: cargo build --release, ffmpeg, python3, node. Usage: tests/end_to_end.sh [WORK_FOLDER]
set -e
cd "$(dirname "$0")/.."
VCM="${VCM:-$PWD/target/release/vcm}"; PY="${PY:-python3}"; W="${1:-$(mktemp -d)}"
[ -z "$(ls -A "$W" 2>/dev/null)" ] || { echo "$W is not empty"; exit 1; }
mkdir -p "$W"; cp tests/truth.edl "$W/"; "$PY" tests/make_media.py "$W/media"
"$VCM" prep "$W/truth.edl" --media "$W/media" --fps 24 --size 640x360 --out "$W/out" > "$W/prep.log"
P="$W/out/Prep/v001"
"$PY" tests/check_movie.py "$P/truth_v001_REF_clean.mp4"
"$PY" tests/check_movie.py "$P/truth_v001_REF_data.mp4" 26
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
# An edit that only exists in After Effects: saved with export_edit.jsx, every frame the same after the trip.
node tests/ae_export.js save "$W"/ae1/AfterEffects/v001/*_build.jsx "$W/from_ae.xml" > /dev/null
"$VCM" prep "$W/from_ae.xml" --media "$W/media" --out "$W/back" > /dev/null
if "$VCM" check "$W/from_ae.xml" | grep -E 'VIEW|OCIO'; then echo "the color setup of the comp came back as effects"; exit 1; fi
"$PY" tests/check_movie.py "$W"/back/Prep/v001/*_REF_clean.mp4
node tests/ae_export.js save tests/ae_edit.jsx "$W/ae_edit.xml" "$W/media" > /dev/null
"$VCM" ae "$W/ae_edit.xml" --media "$W/media" --out "$W/ae5" > /dev/null
node tests/ae_export.js same "$W/media" "$W"/ae5/AfterEffects/v001/*_build.jsx
node tests/ae_export.js save tests/ae_odd.jsx "$W/odd.xml" "$W/media" | grep -q "speed ramp"
"$VCM" check "$W/odd.xml" --media "$W/media" > "$W/odd.log"
for t in "Ramp: Speed ramp" 'Effect "Curves"' 'Effect "3D layer"' "width and height" "Blending mode" "Lost shot"; do grep -q "$t" "$W/odd.log" || { echo "not reported: $t"; exit 1; }; done
# (the rest of the trip, in the real After Effects: tests/ae_run.sh)
# For Premiere and Resolve: what is written reads back as the same cut list, and a changed list does not.
for t in premiere resolve; do "$VCM" $t "$W/truth.edl" --media "$W/media" --fps 24 --size 640x360 --out "$W/hand" > /dev/null; done
for t in Premiere Resolve; do "$VCM" compare "$W/truth.edl" "$W/hand/$t/v001/truth_v001.xml" --fps 24 --size 640x360 | grep -q "The same cut list"; done
if "$VCM" compare "$W/truth.edl" "$W/ae_edit.xml" --fps 24 --size 640x360 > /dev/null 2>&1; then echo "two different edits compared as the same"; exit 1; fi
if command -v lua5.1 > /dev/null; then lua5.1 tests/resolve_stand_in.lua "$W"/hand/Resolve/v001/truth_v001_import.lua; fi
"$VCM" ae "$W/truth.edl" --media "$W/media" --fps 24 --size 640x360 --view off --out "$W/plain" > /dev/null
VCM_LINEAR=1 node tests/ae_stand_in.js "$W"/plain/AfterEffects/v001/*_build.jsx
# Movies: the whole edit and every shot with its handles, in both kinds.
"$VCM" export "$W/truth.edl" --media "$W/media" --fps 24 --size 640x360 --codec h264,prores --out "$W/movies" > /dev/null
for x in mp4 mov; do "$PY" tests/check_movie.py "$W/movies/Exports/v001/truth_v001_stringout.$x"; done
"$PY" tests/check_shots.py "$W/movies/Exports/v001"
# New shots over the plates: the right file, the right version, the right frames.
"$PY" tests/make_renders.py "$W/new"
"$VCM" prep "$W/truth.edl" --media "$W/media" --shots "$W/new/comp" --shots "$W/new/grade" --fps 24 --size 640x360 --out "$W/swap" > "$W/swap.log"
grep -q "New shots: 3 of 6 replaced, 0 unclear" "$W/swap.log"
VCM_RUNS="$W/new/pictures.json" "$PY" tests/check_movie.py "$W/swap/Prep/v001/truth_v001_REF_clean.mp4"
"$VCM" ae "$W/truth.edl" --media "$W/media" --shots "$W/new/comp" --shots "$W/new/grade" --fps 24 --size 640x360 --out "$W/swap" > /dev/null
VCM_RUNS="$W/new/script.json" node tests/ae_stand_in.js "$W"/swap/AfterEffects/v001/*_build.jsx
[ -z "$VCM_KIT" ] && VCM_TRUTH="$W" cargo test -q --release -p vcm-core --test screen -- --ignored --nocapture | grep "viewer:" || [ -n "$VCM_KIT" ]
echo "all good: $W"

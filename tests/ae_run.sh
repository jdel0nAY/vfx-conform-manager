#!/bin/sh
# The whole check in the real After Effects, in three parts. FOLDER must have the same name on both machines if two are used.
#   sh tests/ae_run.sh make FOLDER     footage and scripts (vcm, ffmpeg, python3, node)
# With a finished vcm instead of the sources: VCM=path/to/vcm.exe VCM_KIT=1 PY=python in front of both.
#   After Effects, new empty project: File > Scripts > Run Script File, FOLDER/ae_run.jsx. It takes a few minutes and asks nothing.
#   sh tests/ae_run.sh check FOLDER    measures what After Effects rendered
cd "$(dirname "$0")/.."; W="$2"; VCM="${VCM:-$PWD/target/release/vcm}"; PY="${PY:-python3}"; export VCM PY
E="$W/e2e"; A2="Rec.1886 Rec.709 - Display | ACES 2.0 - SDR 100 nits (Rec.709)"
if [ "$1" = make ]; then
  set -e; [ ! -e "$W" ] || { echo "$W already exists"; exit 1; }
  mkdir -p "$W"; sh tests/end_to_end.sh "$E" & sh tests/color.sh "$W/color"; wait $!
  cp tests/foreign.xml tests/ae_run.jsx tests/ae_edit.jsx adapters/aftereffects/export_edit.jsx "$W/"
  "$VCM" ae "$E/truth.edl" --fps 24 --size 640x360 --out "$W/offline" > /dev/null
  "$VCM" ae "$W/foreign.xml" --media "$E/media" --out "$W/foreign" > "$W/foreign.log"
  # Without a matrix in its frames After Effects takes an HD file for BT.709, which is wrong for this one only.
  "$PY" tests/color_chart.py label "$W/color/media/M_hdr.mov"
  set --; while IFS= read -r l; do set -- "$@" --color "$W/color/media/$l"; done < "$W/color/say.txt"
  "$VCM" ae "$W/color/chart.edl" --media "$W/color/media" --fps 24 --size 1280x720 "$@" --view "$A2" --out "$W/chart" > /dev/null
  echo "ready: $W/ae_run.jsx"; exit 0
fi
[ "$1" = check ] || { sed -n 2,7p tests/ae_run.sh; exit 1; }
bad=0; R="$W/ae"; t() { "$@" || { bad=$((bad + 1)); echo "  FAIL"; }; }
cat "$R/results.txt"; grep -q "^END" "$R/results.txt" || { bad=1; echo "FAIL: the script did not reach its end"; }
grep -qE "^(FAIL|STOPPED|ALERT|QUESTION)" "$R/results.txt" && bad=$((bad + 1))
for m in truth two_1 two_2; do t "$PY" tests/check_movie.py "$R/$m.avi"; done
VCM_RUNS="$E/new/pictures.json" t "$PY" tests/check_movie.py "$R/renders.avi"
t "$PY" tests/same_movie.py "$R/difference.avi" black 12
t "$PY" tests/color_chart.py check "$W/color" "$R/chart.avi" "$A2" 4.5
# What After Effects saved, read by vcm, against what After Effects shows. The clean reference leaves moves and sizes out (240 to 287).
rm -rf "$W/back"; for x in truth edit; do "$VCM" prep "$R/$x.xml" --media "$E/media" --out "$W/back/$x" > "$W/back_$x.log" || bad=$((bad + 1)); done
t "$PY" tests/check_movie.py "$W"/back/truth/Prep/v001/*_REF_clean.mp4
t "$PY" tests/same_movie.py "$R/edit.avi" "$W"/back/edit/Prep/v001/*_REF_clean.mp4 25 40-51,240-287
# The dissolve (frames 40 to 51) mixes in linear light in the comp that vcm builds.
t "$PY" tests/same_movie.py "$R/edit.avi" "$R/rebuilt.avi" 25 40-51
[ $bad = 0 ] && echo "After Effects: all good" || { echo "After Effects: $bad check(s) failed"; exit 1; }

#!/bin/sh
# One edit round Premiere, Resolve and After Effects, each app starting from what the one before saved. FOLDER/TODO.txt says what to do in each.
#   sh tests/apps_run.sh make FOLDER
#   sh tests/apps_run.sh premiere FOLDER    after Premiere: compares, writes the files for Resolve
#   sh tests/apps_run.sh resolve FOLDER     after Resolve: compares, writes the script for After Effects
#   sh tests/apps_run.sh ae FOLDER          after After Effects: compares
#   sh tests/apps_run.sh probe FOLDER       what the apps made of probe.xml, in words
# With a finished vcm instead of the sources: VCM=path/to/vcm.exe PY=python in front. FOLDER must be a full path.
cd "$(dirname "$0")/.."; W="$2"; VCM="${VCM:-$PWD/target/release/vcm}"; PY="${PY:-python3}"; B="$W/back"; bad=0
t() { "$@" || { bad=$((bad + 1)); echo "  FAIL"; }; }
back() { for f in "$@"; do [ -s "$B/$f" ] || { echo "missing: $B/$f"; exit 1; }; done; }
picture() { f="$1"; shift; t "$PY" tests/same_movie.py "$B/$f" "$W"/picture/Exports/v001/*_stringout.mp4 12 "$@"; }
end() { [ $bad = 0 ] && echo "$1: all good" || { echo "$1: $bad check(s) failed"; exit 1; }; }
case "$1" in
make) set -e; [ ! -e "$W" ] || { echo "$W already exists"; exit 1; }
  mkdir -p "$B"; "$PY" tests/make_media.py "$W/media"; "$PY" tests/make_round.py "$W/round.xml" "$W/probe.xml" "file://localhost/$(echo "$W" | sed "s,^/,,")/media/"
  "$VCM" premiere "$W/round.xml" --media "$W/media" --out "$W/1_premiere" > "$W/1_premiere.log"
  "$VCM" export "$W/round.xml" --media "$W/media" --view off --what stringout --codec h264,prores --out "$W/picture" > "$W/picture.log"
  cat > "$W/TODO.txt" <<T
Movies: 640 x 360, 24 fps, whole timeline (448 frames), no color conversion, ProRes 4444, uncompressed or lossless.
Write down the version of each app, and every warning word for word. Save everything in "back".

1. PREMIERE, new project. File > Import: the .xml in 1_premiere/Premiere/v001.
   Sequence > Sequence Settings: note whether "Composite in Linear Color" is on, then switch it off.
   Save the project as back/premiere.prproj. Export the timeline as Final Cut Pro XML, back/premiere.xml, and as a movie, back/premiere.mov.
   Import the .mov in picture/Exports/v001: does it open and play?
   Import probe.xml too, "Composite in Linear Color" off, and export its 264 frames as back/probe_premiere.mov.
   Then: sh tests/apps_run.sh premiere FOLDER
2. RESOLVE, new project. Workspace > Console, Lua: dofile([[full path of the .lua in 2_resolve/Resolve/v001]])
   Copy what the console says to back/resolve.txt. Export the timeline as FCP 7 XML, back/resolve.xml, and as a movie, back/resolve.mov.
   Import the .mov in picture/Exports/v001 here too.
   In another new project: import probe.xml, export its 264 frames as back/probe_resolve.mov.
   Then: sh tests/apps_run.sh resolve FOLDER
3. AFTER EFFECTS, new project. Note whether "Linearize working color space" and "Blend Colors Using 1.0 Gamma" are on (Project Settings, Color), before and after the script, and what it says. Put your own setting back when you are done. File > Scripts > Run Script File: the .jsx in 3_ae/AfterEffects/v001.
   Save the project as back/ae.aep. Render the comp as back/ae.mov.
   Then: sh tests/apps_run.sh ae FOLDER
T
  echo "ready: $W/TODO.txt" ;;
premiere) back premiere.prproj premiere.xml premiere.mov
  for x in prproj xml; do t "$VCM" compare "$W/round.xml" "$B/premiere.$x"; done; picture premiere.mov
  t "$VCM" resolve "$B/premiere.prproj" --media "$W/media" --out "$W/2_resolve" > "$W/2_resolve.log"
  # So the round can go on when the project itself could not be read.
  [ -d "$W/2_resolve" ] || "$VCM" resolve "$B/premiere.xml" --media "$W/media" --out "$W/2_resolve" > "$W/2_resolve.log"
  end Premiere ;;
resolve) back resolve.xml resolve.mov resolve.txt
  cat "$B/resolve.txt"; t "$VCM" compare "$W/round.xml" "$B/resolve.xml"; # The half speed clip: between two source frames Resolve shows the next one. Under the dissolve that cannot be told apart.
  picture resolve.mov 395-395,397-397,399-399,401-401,403-403,405-405 next:406-447
  t "$VCM" ae "$B/resolve.xml" --media "$W/media" --view off --out "$W/3_ae" > "$W/3_ae.log"; end Resolve ;;
ae) back ae.aep ae.mov
  t "$VCM" compare "$W/round.xml" "$B/ae.aep"; picture ae.mov; end "After Effects" ;;
probe) for f in "$B"/probe_*.mov; do echo "$f"; "$PY" tests/read_probe.py "$f"; done ;;
*) sed -n 2,8p tests/apps_run.sh; exit 1 ;;
esac

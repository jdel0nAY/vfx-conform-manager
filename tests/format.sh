#!/bin/sh
# The format file from EGGZ (eggz-conform.json): shot names, handles and what check says follow it, and a file
# that is newer or wrong stops the run. Needs only a built vcm: `cargo build && sh tests/format.sh`.
set -e
VCM=${VCM:-target/debug/vcm}
D=$(mktemp -d)
trap 'rm -rf "$D"' EXIT
cat > "$D/cut.edl" <<'EDL'
TITLE: T
FCM: NON-DROP FRAME

001  A001     V     C        01:00:00:00 01:00:02:00 01:00:00:00 01:00:02:00
* FROM CLIP NAME: A001.mov
002  A002     V     C        01:00:10:00 01:00:12:00 01:00:02:00 01:00:04:00
* FROM CLIP NAME: A002.mov
EDL
fail() { echo "FAIL: $1"; exit 1; }

# 1. No file: today's names.
"$VCM" prep "$D/cut.edl" --fps 24 --size 1920x1080 --out "$D/a" > /dev/null
grep -q '^SH_0010,' "$D/a/Prep/v001/cut_v001_shots.csv" || fail "default names changed"

# 2. A file beside the edit is used, and says what differs.
echo '{"schema":1,"shots":{"prefix":"FR","step":5,"pad":3},"fps":[25],"resolution":[3840,2160]}' > "$D/eggz-conform.json"
"$VCM" prep "$D/cut.edl" --fps 24 --size 1920x1080 --out "$D/b" > "$D/b.txt"
grep -q '^FR_005,' "$D/b/Prep/v001/cut_v001_shots.csv" || fail "prefix, step and digits not used"
grep -q '^FR_010,' "$D/b/Prep/v001/cut_v001_shots.csv" || fail "second shot not FR_010"
grep -q 'runs at 24 fps; the format allows 25' "$D/b.txt" || fail "fps note missing"
grep -q 'is 1920x1080; the format says 3840x2160' "$D/b.txt" || fail "size note missing"

# 3. An option beats the file.
"$VCM" prep "$D/cut.edl" --fps 24 --size 1920x1080 --prefix ZZ --out "$D/c" > /dev/null
grep -q '^ZZ_005,' "$D/c/Prep/v001/cut_v001_shots.csv" || fail "--prefix should win"

# 4. A newer or broken file stops the run, in a sentence.
echo '{"schema":2}' > "$D/new.json"
if "$VCM" prep "$D/cut.edl" --format "$D/new.json" --out "$D/d" 2> "$D/e.txt"; then fail "newer schema was accepted"; fi
grep -q 'schema 2' "$D/e.txt" || fail "no sentence for a newer schema"
[ ! -e "$D/d" ] || fail "something was written"
echo "format file: all good"

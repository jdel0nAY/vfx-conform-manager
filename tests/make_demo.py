"""A made-up edit with the usual trouble in it, using the footage from make_media.py.
Usage: make_demo.py MEDIA_FOLDER OUT.xml [SLIP]   SLIP moves one cut, to make a reference movie that disagrees."""
import random, sys
media, out = sys.argv[1], sys.argv[2]; slip = int(sys.argv[3]) if len(sys.argv) > 3 else 0
R = "<rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate>"
files = {"A001C001_test.mov": 86400, "B002C007_test.mov": 893520, "C003C002_test.mov": 432012, "K010C004_pickup.mov": 86400}
seen = {}
def file(n):
    if n in seen: return f'<file id="{seen[n]}"/>'
    seen[n] = f"file-{len(seen) + 1}"
    return f'<file id="{seen[n]}"><name>{n}</name><pathurl>file://localhost/D%3A/job/footage/{n}</pathurl>{R}<duration>300</duration><timecode>{R}<frame>{files[n]}</frame></timecode><media><video><samplecharacteristics><width>640</width><height>360</height></samplecharacteristics></video></media></file>'
k = 0
def clip(n, a, b, i, extra="", speed=None):
    global k; k += 1
    f = f'<filter><effect><name>Time Remap</name><effectid>timeremap</effectid><effectcategory>motion</effectcategory><effecttype>motion</effecttype><mediatype>video</mediatype><parameter><parameterid>speed</parameterid><name>speed</name><value>{speed}</value></parameter><parameter><parameterid>reverse</parameterid><name>reverse</name><value>FALSE</value></parameter></effect></filter>' if speed else ""
    d = (b - a)
    return f'<clipitem id="c{k}"><name>{n}</name><enabled>TRUE</enabled><duration>300</duration>{R}<start>{a}</start><end>{b}</end><in>{i}</in><out>{i + d}</out>{file(n)}{f}{extra}</clipitem>'
fx = lambda name: f'<filter><effect><name>{name}</name><effectid>{name}</effectid><effecttype>filter</effecttype><mediatype>video</mediatype></effect></filter>'
random.seed(4)
names = list(files)[:3]; cuts = [0]
while cuts[-1] < 900: cuts.append(cuts[-1] + random.choice([14, 18, 26, 34, 48, 61]))
v1 = ""
for j, (a, b) in enumerate(zip(cuts, cuts[1:])):
    if j == 9: b += slip
    if j == 10: a += slip
    n = "K010C004_pickup.mov" if j == 14 else names[j % 3]
    v1 += clip(n, a, b, 20 + (j * 37) % 180, fx("Lumetri Color") if j in (4, 12) else fx("Warp Stabilizer") if j == 17 else "", 50 if j == 6 else 200 if j == 19 else None)
v2 = clip(names[1], cuts[3] + 4, cuts[4] - 3, 90, fx("Ultra Key")) + clip(names[2], cuts[15], cuts[16], 60, fx("Ultra Key"))
title = f'<generatoritem id="t1"><name>Title</name><enabled>TRUE</enabled><duration>300</duration>{R}<start>{cuts[1]}</start><end>{cuts[3]}</end><in>0</in><out>{cuts[3] - cuts[1]}</out><effect><name>Text</name><effectid>Text</effectid><effecttype>generator</effecttype><mediatype>video</mediatype></effect></generatoritem>'
def seq(i, name, tracks, d):
    return f'<sequence id="s{i}"><name>{name}</name><duration>{d}</duration>{R}<timecode>{R}<string>01:00:00:00</string><frame>86400</frame><displayformat>NDF</displayformat></timecode><media><video><format><samplecharacteristics>{R}<width>640</width><height>360</height></samplecharacteristics></format>' + "".join(f"<track>{t}</track>" for t in tracks) + '</video></media></sequence>'
body = seq(1, "Teaser_v07", [v1, v2, title], cuts[-1]) + seq(2, "Teaser_v07_30s", [clip(names[0], 0, 120, 10) + clip(names[2], 120, 260, 40)], 260)
open(out, "w").write(f'<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE xmeml><xmeml version="5"><bin><children>{body}</children></bin></xmeml>')

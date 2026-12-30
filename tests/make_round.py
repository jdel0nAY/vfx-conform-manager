"""One edit with everything a Final Cut XML can carry, over the footage from make_media.py. Usage: make_round.py OUT.xml [PROBE.xml]
PROBE.xml: the same dissolve and freeze written several ways, to see which an app takes."""
import sys
R = "<rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate>"
TC = {"A001C001_test.mov": 86400, "B002C007_test.mov": 893520, "C003C002_test.mov": 432012}; A, B, C = TC
seen = {}; k = 0
def file(n):
    if n in seen: return f'<file id="{seen[n]}"/>'
    seen[n] = f"file-{len(seen) + 1}"
    return f'<file id="{seen[n]}"><name>{n}</name><pathurl>file://localhost/media/{n}</pathurl>{R}<duration>300</duration><timecode>{R}<frame>{TC[n]}</frame></timecode><media><video><samplecharacteristics><width>640</width><height>360</height></samplecharacteristics></video></media></file>'
def p(i, v): return f'<parameter><parameterid>{i}</parameterid><name>{i}</name>{v}</parameter>'
def fx(name, i, kind, *ps): return f'<filter><effect><name>{name}</name><effectid>{i}</effectid><effecttype>{kind}</effecttype><mediatype>video</mediatype>{"".join(ps)}</effect></filter>'
def speed(v, back=False): return fx("Time Remap", "timeremap", "motion", p("speed", f"<value>{v}</value>"), p("reverse", f"<value>{'TRUE' if back else 'FALSE'}</value>"))
def motion(*ps): return fx("Basic Motion", "basic", "motion", *ps)
def keys(*kv): return "".join(f"<keyframe><when>{w}</when><value>{v}</value></keyframe>" for w, v in kv)
def clip(n, a, b, i, extra="", on=True, what=None, long=None, of=300):
    global k; k += 1; d = b - a if b >= 0 and a >= 0 else long
    return f'<clipitem id="c{k}"><name>{n}</name><enabled>{"TRUE" if on else "FALSE"}</enabled><duration>{of}</duration>{R}<start>{a}</start><end>{b}</end><in>{i}</in><out>{i + d}</out>{what or file(n)}{extra}</clipitem>'
def mix(a, b, more="", align="center"): return f'<transitionitem><start>{a}</start><end>{b}</end><alignment>{align}</alignment>{R}<effect><name>Cross Dissolve</name><effectid>Cross Dissolve</effectid><effecttype>transition</effecttype><mediatype>video</mediatype>{more}</effect></transitionitem>'
def seq(i, name, tracks, d): return f'<sequence id="{i}"><name>{name}</name><duration>{d}</duration>{R}<timecode>{R}<string>01:00:00:00</string><frame>86400</frame><displayformat>NDF</displayformat></timecode><media><video><format><samplecharacteristics>{R}<width>640</width><height>360</height><pixelaspectratio>square</pixelaspectratio></samplecharacteristics></format>' + "".join(f"<track>{t}</track>" for t in tracks) + "</video></media></sequence>"
nest = seq("inner", "Nested", [clip(A, 0, 24, 200) + clip(C, 24, 60, 90)], 60)
# in, out and key times of a retimed clip count its own frames, a backwards one from its end, as Premiere and Resolve do.
# 0 plain, 48 dissolve around 96, 144 twice the speed (source 120), 168 backwards (199 down to 176), 192 nest, 240 plain
# under layers, 400 dissolve into half speed, 448 end.
v1 = clip(A, 0, 48, 40) + clip(B, 48, -1, 30, long=54) + mix(90, 102) + clip(C, -1, 144, 54, long=54) + clip(A, 144, 168, 60, speed(200), of=150) + clip(B, 168, 192, 100, speed(100, True)) \
    + clip("Nested", 192, 240, 6, what=nest) + clip(C, 240, -1, 120, long=166) + mix(394, 406) + clip(A, -1, 448, 40, speed(50), long=54, of=600)
place = motion(p("scale", "<value>50</value>"), p("rotation", "<value>0</value>"), p("center", "<value><horiz>0.25</horiz><vert>-0.25</vert></value>"))
move = motion(p("scale", "<value>50</value>" + keys((10, 30), (33, 60))), p("center", "<value><horiz>0</horiz><vert>0</vert></value>" + keys((10, "<horiz>-0.2</horiz><vert>0</vert>"), (33, "<horiz>0.2</horiz><vert>0.1</vert>"))))
half = fx("Opacity", "opacity", "motion", p("opacity", "<value>50</value>"))
modes = ["multiply", "screen", "add", "darken", "lighten", "difference", "hardlight", "softlight"]
v2 = clip(B, 0, 24, 70, place) + clip(A, 24, 40, 10, on=False) + clip(B, 240, 264, 10, move) + clip(A, 264, 272, 210, half) \
    + "".join(clip(A, 272 + 8 * n, 280 + 8 * n, 20 + 8 * n, f"<compositemode>{m}</compositemode>") for n, m in enumerate(modes)) \
    + clip(B, 344, 368, 50, speed(200) + motion(p("scale", "<value>50</value>" + keys((52, 30), (70, 60)))), of=150) \
    + clip(B, 368, 392, 33, speed(0))
open(sys.argv[1], "w").write(f'<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE xmeml><xmeml version="5">{seq("outer", "Round trip", [v1, v2], 448)}</xmeml>')

if len(sys.argv) > 2:
    seen.clear()
    ratio = "<wipecode>0</wipecode><wipeaccuracy>100</wipeaccuracy><startratio>0</startratio><endratio>1</endratio><reverse>FALSE</reverse>"
    # Dissolves of 12 frames in the middle of 48: at 24 as in the edit above, 72 with its ratio, 120 clips that meet at the cut
    # with its ratio, 168 with its ratio and Premiere's own fields. Freezes on frame 33: 192 at 0%, 216 at 1%, 240 marked as a still.
    def pair(at, more, meet=False, x=""):
        a, b = (at + 24, at + 24) if meet else (-1, -1)
        return clip(A, at, a, 40, long=30) + mix(at + 18, at + 30, more).replace("<effect>", x + "<effect>") + clip(B, b, at + 48, 60 if meet else 54, long=30)
    still = "<stillframe>TRUE</stillframe><stillframeoffset>33</stillframeoffset>"
    v = pair(0, "") + pair(48, ratio) + pair(96, ratio, True) + pair(144, ratio, x=f"<cutPointTicks>{6 * 10584000000}</cutPointTicks>") \
        + clip(C, 192, 216, 33, speed(0)) + clip(C, 216, 240, 3300, speed(1), of=30000) + clip(C, 240, 264, 33, still)
    open(sys.argv[2], "w").write(f'<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE xmeml><xmeml version="5">{seq("probe", "Probe", [v], 264)}</xmeml>'.replace("file://localhost/media/", sys.argv[3] if len(sys.argv) > 3 else "file://localhost/media/"))

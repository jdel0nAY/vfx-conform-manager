"""Which way of writing a dissolve and a freeze an application took: reads the movie it made of PROBE.xml (see make_round.py).
Usage: read_probe.py MOVIE"""
import subprocess, sys
raw = subprocess.run(["ffmpeg", "-v", "error", "-i", sys.argv[1], "-vf", "scale=640:360,format=gray", "-f", "rawvideo", "-"], stdout=subprocess.PIPE, check=True).stdout
S = 640 * 360
def cells(f): return [raw[f * S + (y * 40 + 20) * 640 + x * 40 + 20] for y in range(4) for x in range(4)]
print(f"  {len(raw) // S} frames (want 264)")
for at, name in [(0, "dissolve, no ratio"), (48, "dissolve with its ratio"), (96, "ratio, clips meet at the cut"), (144, "ratio and cutPointTicks")]:
    # Mixed: squares that are neither black nor white in the middle of the dissolve.
    mixed = [f for f in range(at + 18, at + 30) if any(50 < c < 200 for c in cells(f))]
    print(f"  {name}: {'mixes, ' + str(len(mixed)) + ' of 12 frames' if mixed else 'DOES NOT MIX'}")
for at, name in [(192, "freeze at 0%"), (216, "freeze at 1%"), (240, "freeze as a still")]:
    shown = [sum((c > 125) << i for i, c in enumerate(cells(f)[4:15])) for f in range(at, at + 24)]
    print(f"  {name}: {'holds frame ' if len(set(shown)) == 1 else 'MOVES, frames '}{shown[0]}{'' if len(set(shown)) == 1 else ' to ' + str(shown[-1])} (want 33)")

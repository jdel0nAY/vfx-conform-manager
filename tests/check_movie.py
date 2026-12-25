"""Read the frame code of every frame of a rendered movie and compare it with truth.json."""
import json, math, os, subprocess, sys
movie, top = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 0
runs = json.load(open(os.environ.get("VCM_RUNS") or os.path.join(os.path.dirname(__file__), "truth.json")))["runs"]
raw = subprocess.run(["ffmpeg", "-v", "error", "-i", movie, "-vf", f"crop=640:360:0:{top},format=gray", "-f", "rawvideo", "-"], stdout=subprocess.PIPE, check=True).stdout
size = 640 * 360; frames = len(raw) // size; bad = 0
want_total = runs[-1]["to"] + 1
for f in range(min(frames, want_total)):
    p = raw[f * size:(f + 1) * size]
    bits = [p[(r * 40 + 20) * 640 + c * 40 + 20] > 125 for r in range(4) for c in range(4)]
    got = (sum(b << i for i, b in enumerate(bits[:4])), sum(b << i for i, b in enumerate(bits[4:15])))
    r = next(r for r in runs if r["from"] <= f <= r["to"])
    want = (r["clip"], r["start"] + math.floor((f - r["from"]) * r["step"]))
    if got != want:
        bad += 1; print(f"frame {f}: shows clip/frame {got}, should be {want}")
print(f"{movie.split('/')[-1]}: {frames} frames (want {want_total}), {bad} wrong")
sys.exit(bool(bad or frames != want_total))

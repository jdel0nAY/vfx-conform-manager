"""Compare two movies picture by picture: every frame is cut in 16 x 16 cells, and no cell may differ by more than LIMIT of 255.
One frame too early or late moves the frame code, which is far more than that.
Usage: same_movie.py A B LIMIT [FROM-TO,FROM-TO frames left out] [next:FROM-TO frames that may also show the next picture]   or: same_movie.py A black LIMIT"""
import subprocess, sys
def cells(movie): return subprocess.run(["ffmpeg", "-v", "error", "-i", movie, "-vf", "format=gray,scale=16:16:flags=area", "-f", "rawvideo", "-"], stdout=subprocess.PIPE, check=True).stdout
a, b, limit = cells(sys.argv[1]), sys.argv[2], float(sys.argv[3])
b = bytes(len(a)) if b == "black" else cells(b)
skip = {f for r in sys.argv[4:] if not r.startswith("next:") for x, y in [p.split("-") for p in r.split(",")] for f in range(int(x), int(y) + 1)}
nxt = [tuple(map(int, r[5:].split("-"))) for r in sys.argv[4:] if r.startswith("next:")]
n = len(a) // 256; bad = [] if len(a) == len(b) and n else ["lengths"]; worst = 0
for f in range(min(n, len(b) // 256)):
    # The last picture has no next one to look at.
    if f in skip or (f + 1 == len(b) // 256 and any(x <= f <= y for x, y in nxt)): continue
    d = min(max(abs(x - y) for x, y in zip(a[f * 256:f * 256 + 256], b[g * 256:g * 256 + 256])) for g in [f, f + 1][:1 + (f + 1 < len(b) // 256 and any(x <= f <= y for x, y in nxt))]); worst = max(worst, d)
    if d > limit: bad.append(f)
print(f"{sys.argv[1].replace(chr(92), '/').split('/')[-1]} against {sys.argv[2].replace(chr(92), '/').split('/')[-1]}: {n} and {len(b) // 256} frames, {len(bad)} wrong{' ' + str(bad[:12]) if bad else ''}, worst cell {worst} of 255")
sys.exit(bool(bad))

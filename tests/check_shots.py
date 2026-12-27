"""Every frame of every exported shot must carry the number of the source frame export.txt says it is."""
import json, os, re, subprocess, sys
folder = sys.argv[1]; clips = {"A001C001_test.mov": 0, "B002C007_test.mov": 1, "C003C002_test.mov": 2}
truth = {r["clip"] for r in json.load(open(os.path.join(os.path.dirname(__file__), "truth.json")))["runs"]}; order = sorted(truth)
seen = bad = movies = 0
for name, frames, file, first in re.findall(r"shots/(\S+): (\d+) frames, from (\S+) frame (\d+)", open(folder + "/export.txt").read()):
    for path in [p for p in (f"{folder}/shots/{name}.mp4", f"{folder}/shots/{name}.mov") if os.path.exists(p)]:
        raw = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-vf", "format=gray", "-f", "rawvideo", "-"], stdout=subprocess.PIPE, check=True).stdout
        size = 640 * 360; n = len(raw) // size; movies += 1
        if n != int(frames): bad += 1; print(path, "has", n, "frames, not", frames)
        for f in range(n):
            p = raw[f * size:(f + 1) * size]; bits = [p[(r * 40 + 20) * 640 + c * 40 + 20] > 125 for r in range(4) for c in range(4)]
            got = (sum(b << i for i, b in enumerate(bits[:4])), sum(b << i for i, b in enumerate(bits[4:15]))); seen += 1
            if got != (order[clips[file]], int(first) + f): bad += 1; print(path, "frame", f, "shows", got, "not", (order[clips[file]], int(first) + f))
print(f"exported shots: {movies} movies, {seen} frames, {bad} wrong"); sys.exit(bool(bad or not movies))

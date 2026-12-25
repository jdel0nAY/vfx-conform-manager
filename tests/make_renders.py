"""Made-up new shots for tests/truth.edl. Their pictures carry the clip number plus 8 and the plate's frame
number, so a finished movie shows both that the right file is used and that no frame moved.
Usage: make_renders.py FOLDER   also writes pictures.json and script.json beside it: what must be seen."""
import json, os, subprocess, sys
from make_media import W, H, frame
out = sys.argv[1]; os.makedirs(out + "/comp"); os.makedirs(out + "/grade")
def render(path, codes, *args):
    p = subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray", "-s", f"{W}x{H}", "-r", "24", "-i", "-", *args, path], stdin=subprocess.PIPE)
    for c in codes: p.stdin.write(frame(*c))
    p.stdin.close(); return p.wait()
movie = lambda tc: ["-c:v", "libx264", "-preset", "veryfast", "-crf", "12", "-pix_fmt", "yuv420p", "-timecode", tc]
bad = 0
# First shot: plate frames 40 to 103, eight more than needed at each end. The old version is the wrong picture.
bad |= render(out + "/comp/A001C001_test_comp_v001.mov", [(12, n) for n in range(40, 104)], *movie("01:00:01:16"))
bad |= render(out + "/comp/A001C001_test_comp_v002.mov", [(9, n) for n in range(40, 104)], *movie("01:00:01:16"))
# Fifth shot, double speed, with the speed in the render: as long as the cut.
bad |= render(out + "/comp/B002C007_test_fast_v001.%04d.png", [(10, 96 + 2 * n) for n in range(24)], "-start_number", "1001")
# Last shot, backwards, from a grade of a piece of the plate.
bad |= render(out + "/grade/C003C002_test_graded.mov", [(11, n) for n in range(100, 164)], *movie("05:00:04:16"))
runs = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "truth.json")))["runs"]
for i, k in ((0, 9), (4, 10), (5, 11)): runs[i]["clip"] = k
json.dump({"runs": runs}, open(out + "/pictures.json", "w"))
for i, name, start, step in ((0, "A001C001_test_comp_v002.mov", 8, 1), (4, "B002C007_test_fast_v001.1001.png", 0, 1), (5, "C003C002_test_graded.mov", 55, -1)): runs[i].update(name=name, start=start, step=step)
json.dump({"runs": runs}, open(out + "/script.json", "w"))
sys.exit(bad)

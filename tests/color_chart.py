"""A colour chart in every kind of file, and the check of the movies made from it. The values are the official
OpenColorIO's (core/tests/fixtures/color_truth.csv).
  tests/color_chart.py make FOLDER
  tests/color_chart.py check FOLDER MOVIE VIEW [LIMIT of 255, 3 unless said]
  tests/color_chart.py label MOVIE"""
import csv, json, os, struct, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
W, H = 1280, 720; P = W // 10  # HD, because programs guess the matrix of an untagged file from its size
# File name, and whether the space has to be said by hand because nothing in the file tells.
FILES = {"ACEScg": ("Q_ACEScg.exr", 0), "S-Log3 S-Gamut3": ("R_S-Log3_S-Gamut3.mov", 0), "ARRI LogC3 (EI800)": ("A_LogC3.mov", 0), "ARRI LogC4": ("B_LogC4.mov", 0), "S-Log3 S-Gamut3.Cine": ("C_SLog3_SGamut3Cine.mov", 0), "V-Log V-Gamut": ("D_VLog_VGamut.mov", 0),
         "CanonLog3 CinemaGamut D55": ("E_clog.mov", 1), "Log3G10 REDWideGamutRGB": ("F_Log3G10.mov", 0), "BMDFilm WideGamut Gen5": ("G_bmd.mov", 1), "DaVinci Intermediate WideGamut": ("H_dwg.mov", 1),
         "Apple Log": ("I_AppleLog.mov", 0), "ACEScct": ("J_ACEScct.mov", 0), "ACES2065-1": ("K_ACES2065-1.exr", 0), "Linear Rec.709 (sRGB)": ("L_lin_rec709.exr", 0),
         "Rec.2100-PQ - Display | ACES 2.0 - HDR 1000 nits (Rec.2020)": ("M_hdr.mov", 0), "Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video": ("N_graded.mov", 1),
         "Rec.1886 Rec.709 - Display | ACES 2.0 - SDR 100 nits (Rec.709)": ("O_graded.mov", 1), "sRGB - Display | ACES 1.0 - SDR Video": ("P_graded.mov", 1)}
def table():
    t = {}
    for r in csv.reader(open(HERE + "/../core/tests/fixtures/color_truth.csv"), delimiter=";"):
        s = t.setdefault(r[0], {"in": {}, "views": {}}); v = [float(x) for x in r[2:]]
        s["in"].setdefault(r[1], []).append(v[:3]); s["views"].setdefault(r[1], []).append(v[3:])
    return t
def make(out):
    os.makedirs(out + "/media"); clips = []; edl = ["TITLE: chart", "FCM: NON-DROP FRAME", ""]; tc = lambda f: "01:00:%02d:%02d" % (f // 24, f % 24)
    for n, (space, d) in enumerate(table().items()):
        name, say = FILES[space]; path = f"{out}/media/{name}"; patches = next(iter(d["in"].values()))
        if name.endswith("exr"):
            rows = b"".join(struct.pack("<f", patches[x // P][c]) for c in (1, 2, 0) for x in range(W))
            raw = b"".join(rows[c * W * 4:(c + 1) * W * 4] * H for c in range(3)); src = "gbrpf32le"
            enc = ["-c:v", "exr", "-format", "half" if name[0] == "K" else "float", "-update", "1"]; frames = 1
        else:
            row = b"".join(struct.pack("<3H", *[round(min(max(c, 0), 1) * 65535) for c in patches[x // P]]) for x in range(W)); raw = row * H * 24; src = "rgb48le"; frames = 24
            m = ("bt2020", "smpte2084", "bt2020nc", "bt2020") if "PQ" in space else ("bt709", "bt709", "bt709", "bt709") if "graded" in name else ("unknown", "unknown", "bt709", "bt709")
            enc = ["-vf", f"scale=out_color_matrix={m[3]}:out_range=tv:flags=accurate_rnd+full_chroma_int,format=yuv444p10le,setparams=color_primaries={m[0]}:color_trc={m[1]}:colorspace={m[2]}", "-c:v", "prores_ks", "-profile:v", "4444", "-qscale:v", "1"]
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", src, "-s", f"{W}x{H}", "-r", "24", "-i", "-", *enc, "-frames:v", str(frames), path], input=raw, check=True)
        if name.endswith("mov") and m[1] != "unknown":
            # Some files name their matrix in the container only, and newer ffmpegs forget it on the way: make these such files.
            b = bytearray(open(path, "rb").read()); at = b.find(b"icpf")
            while at >= 0: b[at + 18:at + 21] = b"\2\2\2"; at = b.find(b"icpf", at + 4)
            open(path, "wb").write(b)
        edl += ["%03d  AX V C 00:00:00:00 00:00:00:08 %s %s" % (n + 1, tc(n * 8), tc(n * 8 + 8)), "* FROM CLIP NAME: " + name, ""]
        clips.append({"file": name, "space": space, "say": bool(say), "views": d["views"]})
    open(out + "/chart.edl", "w").write("\n".join(edl)); json.dump({"clips": clips}, open(out + "/chart.json", "w"))
    print("\n".join(f"{c['file']}={c['space']}" for c in clips if c["say"]))
def check(out, movie, view, limit=3):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", movie, "-vf", "scale=in_color_matrix=bt709:in_range=tv:flags=accurate_rnd+full_chroma_int,format=rgb24", "-f", "rawvideo", "-"], stdout=subprocess.PIPE, check=True).stdout
    bad = 0; worst = 0; seen = 0
    for n, c in enumerate(json.load(open(out + "/chart.json"))["clips"]):
        for k, want in enumerate(c["views"].get(view, [])):
            at = (((n * 8 + 4) * H + H // 2) * W + k * P + P // 2) * 3; got = raw[at:at + 3]; want = [min(max(x, 0), 1) * 255 for x in want]
            seen += 1
            # Next to black one step of a 10-bit file is about 5 of 255 on this curve, so 10 is allowed there.
            ok = all(abs(a - b) <= (float(limit) if b > 10 else 10) for a, b in zip(got, want))
            worst = max([worst] + [abs(a - b) for a, b in zip(got, want) if b > 10])
            if not ok: bad += 1; print(c["file"], "patch", k, "is", list(got), "should be", [round(x) for x in want])
    tags = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v", "-show_entries", "stream=color_space,color_transfer,color_primaries,color_range", "-of", "csv=p=0", movie], stdout=subprocess.PIPE, text=True, check=True).stdout.strip()
    if movie.endswith(".mp4") and tags != "tv,bt709,bt709,bt709": bad += 1; print("the movie's tags are", tags)
    print(f"movie chart, {view}: {seen} patches, {bad} wrong, worst difference {worst:.1f} of 255 (near black left out)"); sys.exit(bool(bad or not seen))
def shots(out, folder, view, limit=3):
    """Every shot movie alone, in both kinds: the same patches."""
    bad = seen = 0
    for n, c in enumerate(json.load(open(out + "/chart.json"))["clips"]):
        for x in ("mp4", "mov"):
            raw = subprocess.run(["ffmpeg", "-v", "error", "-i", f"{folder}/SH_{n + 1:03d}0_v001.{x}", "-frames:v", "1", "-vf", "scale=in_color_matrix=bt709:in_range=tv:flags=accurate_rnd+full_chroma_int,format=rgb24", "-f", "rawvideo", "-"], stdout=subprocess.PIPE, check=True).stdout
            for k, want in enumerate(c["views"].get(view, [])):
                at = (H // 2 * W + k * P + P // 2) * 3; seen += 1
                if len(raw) != W * H * 3 or any(abs(a - min(max(b, 0), 1) * 255) > (limit if b * 255 > 10 else 10) for a, b in zip(raw[at:at + 3], want)): bad += 1; print(c["file"], x, "patch", k, "is", list(raw[at:at + 3]), "should be", [round(v * 255) for v in want])
    print(f"shot charts, {view}: {seen} patches, {bad} wrong"); sys.exit(bool(bad or not seen))
def label(path):
    """Rec.2020 PQ in the frames too, as cameras and grading programs write it."""
    b = bytearray(open(path, "rb").read()); at = b.find(b"icpf")
    while at >= 0: b[at + 18:at + 21] = b"\x09\x10\x09"; at = b.find(b"icpf", at + 4)
    open(path, "wb").write(b)
{"make": make, "check": check, "shots": shots, "label": label}[sys.argv[1]](*sys.argv[2:])

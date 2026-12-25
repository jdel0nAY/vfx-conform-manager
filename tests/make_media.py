"""Made-up footage whose every frame carries its own identity: four grey blocks hold the clip number and
eleven more hold the frame number, so a rendered frame can be read back and compared with the truth."""
import subprocess, sys, os
W, H = 640, 360
def frame(clip, n):
    bits = [(clip >> i) & 1 for i in range(4)] + [(n >> i) & 1 for i in range(11)] + [1]
    rows = []
    shade = 40 + clip * 12
    for r in range(4):
        line = b''.join(bytes([225 if bits[r * 4 + c] else 25]) * 40 for c in range(4)) + bytes([(shade + (n * 3) % 60)]) * (W - 160)
        rows.append(line * 40)
    return b''.join(rows) + bytes([shade + 60]) * (W * (H - 160))
if __name__ == "__main__":
    out = sys.argv[1]; os.makedirs(out, exist_ok=True)
    clips = [("A001C001_test", 1, "24", 300, "01:00:00:00"), ("B002C007_test", 2, "24", 300, "10:20:30:00"), ("C003C002_test", 3, "24", 300, "05:00:00:12"), ("D004_hs", 4, "48", 400, "00:00:00:00")]
    ps = []
    for name, k, fps, n, tc in clips:
        p = subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray", "-s", f"{W}x{H}", "-r", fps, "-i", "-", "-c:v", "libx264", "-preset", "veryfast", "-crf", "12", "-pix_fmt", "yuv420p", "-timecode", tc, f"{out}/{name}.mov"], stdin=subprocess.PIPE)
        for i in range(n): p.stdin.write(frame(k, i))
        p.stdin.close(); ps.append(p)
    os.makedirs(f"{out}/seq", exist_ok=True)
    p = subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray", "-s", f"{W}x{H}", "-r", "24", "-i", "-", "-start_number", "1001", f"{out}/seq/E005_comp.%04d.png"], stdin=subprocess.PIPE)
    for i in range(60): p.stdin.write(frame(5, i))
    p.stdin.close(); ps.append(p)
    sys.exit(max(p.wait() for p in ps))

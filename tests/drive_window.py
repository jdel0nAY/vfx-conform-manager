"""Drives the real window (Linux, WebKitWebDriver): open, link, compare, build, stop, prep.
Usage: xvfb-run -a dbus-run-session python3 tests/drive_window.py EMPTY_FOLDER MEDIA_FOLDER [screenshot.png]"""
import base64, glob, json, os, shutil, subprocess, sys, time, urllib.request
here = os.path.dirname(os.path.abspath(__file__)); root = os.path.dirname(here)
out, media = map(os.path.abspath, sys.argv[1:3])
os.makedirs(out + "/footage")
for n in ("A001C001_test", "B002C007_test", "C003C002_test"): shutil.copy(f"{media}/{n}.mov", out + "/footage")
py = lambda *a: subprocess.run([sys.executable, here + "/make_demo.py", out + "/footage", *a], check=True)
py(out + "/Teaser_v07.xml"); py(out + "/slip.xml", "2")  # the reference has one cut two frames late
vcm = root + "/target/release/vcm"
subprocess.run([vcm, "prep", out + "/slip.xml", "--media", out + "/footage", "--out", out + "/ref"], check=True, stdout=subprocess.DEVNULL)
shutil.move(glob.glob(out + "/ref/Prep/v001/*REF_clean.mp4")[0], out + "/Teaser_v07_ref.mp4")
open(out + "/broken.edl", "w").write("hello\n")

env = {**os.environ, "TAURI_AUTOMATION": "true", "TAURI_WEBVIEW_AUTOMATION": "true"}
driver = subprocess.Popen(["WebKitWebDriver", "--port=4455"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); time.sleep(1.5)
def req(method, path, body=None):
    r = urllib.request.Request("http://127.0.0.1:4455" + path, method=method, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json"})
    return json.load(urllib.request.urlopen(r, timeout=30))["value"]
s = None
def js(code, *args): return req("POST", s + "/execute/sync", {"script": code, "args": list(args)})
def text(i): return " ".join(js("return document.getElementById(arguments[0]).innerText", i).split())
def click(i): js("document.getElementById(arguments[0]).click()", i)
def idle():
    time.sleep(.3)
    for _ in range(200):
        if not js("return document.getElementById('open').disabled"): return
        time.sleep(.2)
    raise SystemExit("the window stayed busy")
def drop(p): js("window.__TAURI__.event.emit('tauri://drag-drop',{paths:[arguments[0]],position:{x:9,y:9}})", out + "/" + p); idle()
bad = 0
def expect(what, got, want):
    global bad; ok = want in got; bad += not ok
    print("ok  " if ok else "FAIL", what, "|", got if not ok else want)
try:
    s = "/session/" + req("POST", "/session", {"capabilities": {"alwaysMatch": {"webkitgtk:browserOptions": {"binary": root + "/target/release/vcm-app", "args": []}}}})["sessionId"]
    time.sleep(1.5)
    drop("broken.edl"); expect("a broken file says so", text("start"), "no picture clips")
    drop("Teaser_v07.xml"); expect("opens", text("facts"), "640x360 24 fps 00:00:39:12"); expect("flags", text("chips"), "Risky 5 Will change 3")
    drop("footage"); expect("links", text("media"), "3 of 4 linked")
    drop("Teaser_v07_ref.mp4"); expect("compares", text("ref"), "32 of 33 cuts match"); expect("finds the late cut", text("list"), "Movie cuts 2 frames later")
    if len(sys.argv) > 3:
        js("document.querySelector('#list li:nth-child(2)').click()"); time.sleep(.3)
        open(sys.argv[3], "wb").write(base64.b64decode(req("GET", s + "/screenshot")))
    click("ae"); idle(); expect("builds the script", text("status"), "Script v001 is ready")
    click("prep"); time.sleep(.6); click("act"); idle(); expect("stops", text("status"), "Nothing was kept"); expect("leaves no half package", str(glob.glob(out + "/Teaser_v07_conform/Prep/*")), "[]")
    click("prep"); idle(); expect("makes the package", text("status"), "Package v001 is ready"); expect("files", str(len(os.listdir(out + "/Teaser_v07_conform/Prep/v001"))), "7")
    js("const s=document.getElementById('seq');s.value=1;s.dispatchEvent(new Event('change'))"); idle(); expect("changes sequence", text("facts"), "00:00:10:20")
    expect("a file another sequence uses is not missing here", str("Missing" in text("chips")), "False")
finally:
    if s: req("DELETE", s)
    driver.terminate()
sys.exit(bad > 0)

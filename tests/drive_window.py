"""Drives the real window (Linux, WebKitWebDriver): open, link, compare, build, stop, prep.
Usage: xvfb-run -a -s '-screen 0 1400x900x24' dbus-run-session python3 tests/drive_window.py EMPTY_FOLDER MEDIA_FOLDER [SCREENSHOT_FOLDER]"""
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
sys.path.insert(0, here); from make_media import W, H, frame
os.makedirs(out + "/vfx"); shots = {"A001C001_test_comp_v001": 9, "A001C001_test_comp_v002": 10, "C003C002_test_graded_v001": 11}
for n, k in shots.items():  # whole plates with another picture, in two versions
    p = subprocess.Popen(["ffmpeg", "-v", "error", "-f", "rawvideo", "-pix_fmt", "gray", "-s", f"{W}x{H}", "-r", "24", "-i", "-", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", f"{out}/vfx/{n}.mov"], stdin=subprocess.PIPE)
    for i in range(300): p.stdin.write(frame(k, i))
    p.stdin.close(); p.wait()
shutil.copy(here + "/truth.edl", out)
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
def drop(*p): js("window.__TAURI__.event.emit('tauri://drag-drop',{paths:arguments[0],position:{x:9,y:9}})", [out + "/" + n for n in p]); idle()
def goal(g): js("const t=document.getElementById('target');t.value=arguments[0];t.dispatchEvent(new Event('change'))", g); idle()
def shot(n):
    if len(sys.argv) > 3: time.sleep(.3); open(f"{sys.argv[3]}/{n}.png", "wb").write(base64.b64decode(req("GET", s + "/screenshot")))
def key(k): js("document.dispatchEvent(new KeyboardEvent('keydown',{key:arguments[0],bubbles:true}))", k); time.sleep(.35)
# Average colour difference between the picture on screen now and the one kept before.
KEEP = "const c=document.getElementById('picture');const d=c.getContext('2d').getImageData(0,0,c.width,c.height).data;"
def keep(): js(KEEP + "window.kept=d")
def moved(): return js(KEEP + "let n=0;if(!window.kept||kept.length!==d.length)return -1;for(let i=0;i<d.length;i+=4)n+=Math.abs(d[i]-kept[i])+Math.abs(d[i+1]-kept[i+1])+Math.abs(d[i+2]-kept[i+2]);return n/(d.length/4*3)")
bad = 0
def expect(what, got, want):
    global bad; ok = want in got; bad += not ok
    print("ok  " if ok else "FAIL", what, "|", got if not ok else want)
try:
    s = "/session/" + req("POST", "/session", {"capabilities": {"alwaysMatch": {"webkitgtk:browserOptions": {"binary": root + "/target/release/vcm-app", "args": []}}}})["sessionId"]
    time.sleep(1.5)
    expect("opens wide, with room for the viewer", js("return document.getElementById('app').clientWidth>=1000?'wide':'narrow '+document.getElementById('app').clientWidth"), "wide")
    drop("broken.edl"); expect("a broken file says so", text("start"), "no picture clips")
    # The format file from EGGZ beside an edit sets the shot name and handles; a newer one stops the open.
    os.makedirs(out + "/fmt"); shutil.copy(here + "/truth.edl", out + "/fmt/cut.edl")
    open(out + "/fmt/eggz-conform.json", "w").write('{"schema":1,"egg":{"name":"FRANKY"},"shots":{"prefix":"FR"},"handles":12}')
    drop("fmt/cut.edl"); expect("the format file sets the shot name", js("return document.getElementById('prefix').value"), "FR"); expect("and the handles", js("return document.getElementById('handles').value"), "12"); expect("and says where it came from", text("status"), "Format from EGGZ: FRANKY")
    js("document.getElementById('prefix').value='SH';document.getElementById('handles').value='8'")
    open(out + "/fmt/eggz-conform.json", "w").write('{"schema":2}')
    drop("fmt/cut.edl"); expect("a newer format file stops the open", text("status") + " " + text("start"), "schema 2")
    # A list says neither size nor rate: both are asked for, filled in, and can be changed again.
    drop("truth.edl"); expect("asks for size and rate", text("guess"), "does not say its size or frame rate"); expect("shows the rate it guessed", js("return document.getElementById('fps').value"), "24"); expect("and the size", js("return wpx.value+'x'+hpx.value"), "1920x1080")
    drop("footage"); expect("offers the footage's size", text("same"), "Footage is 640x360"); shot("ask"); click("same"); idle(); expect("takes it", text("facts"), "640x360 24 fps")
    setv = lambda i, x: (js("const e=document.getElementById(arguments[0]);e.value=arguments[1];e.dispatchEvent(new Event('change'))", i, x), idle())
    setv("fps", "25"); expect("another rate, the same size", text("facts"), "640x360 25 fps"); drop("Teaser_v07_ref.mp4"); expect("a movie at another rate is not compared", text("ref"), "runs at 24")
    setv("fps", "24"); expect("the right rate compares it after all", text("ref"), "cuts match"); click("ref-x"); idle()
    setv("fps", "48"); expect("48 is in the menu", js("return document.getElementById('fps').value") + " " + text("facts"), "48 640x360 48 fps"); setv("fps", "47.95"); expect("47.95 stays chosen", js("return document.getElementById('fps').value"), "47.95"); setv("fps", "24")
    setv("hpx", "5"); expect("a size that cannot be", text("status"), "between 16 and 16384"); expect("puts the old one back", js("return hpx.value"), "360"); setv("hpx", "320"); expect("a size by hand", text("facts"), "640x320 24 fps"); expect("says where it saves", text("out"), "truth_conform")
    click("wide"); time.sleep(1.2)
    drop("Teaser_v07.xml"); expect("an edit that says both is not asked", str(js("return document.getElementById('guess').hidden")), "True"); expect("opens", text("facts"), "640x360 24 fps 00:00:39:12"); expect("flags", text("chips"), "Risky 5 Will change 3")
    drop("footage"); expect("links", text("media"), "3 of 4 linked")
    drop("Teaser_v07_ref.mp4"); expect("compares", text("ref"), "30 of 31 cuts match"); expect("finds the late cut", text("list"), "Movie cuts 2 frames later")
    js("document.querySelector('#list li:nth-child(2)').click()"); shot("small")
    expect("lists both sequences", text("ticked"), "2 of 2 sequences go out")
    click("wide"); time.sleep(1.5); expect("opens wide", js("return document.getElementById('app').className"), "wide")
    expect("the list and the playhead agree", text("tc"), "01:00:04:23")
    keep(); key("ArrowRight"); expect("steps one frame", text("tc"), "01:00:05:00"); expect("and shows another picture", str(moved() > 0.5), "True")
    key("ArrowLeft"); expect("and the same one when stepping back", str(moved()), "0")
    js("document.querySelector('[data-m=split]').click()"); time.sleep(.6); shot("split"); js("document.querySelector('[data-m=diff]').click()"); time.sleep(.6)
    dark = lambda: js(KEEP + "let n=0;for(let i=0;i<d.length;i+=4)n+=d[i]+d[i+1]+d[i+2];return n/(d.length/4*3)")
    good = dark()
    js("[...document.querySelectorAll('#list li')].find(l=>l.innerText.includes('frames later')).click()"); time.sleep(.8); shot("late_cut"); late = dark()
    expect(f"difference is dark on a good shot ({good:.1f}) and lit where the cut is late ({late:.1f})", str(late > 5 * good and good < 4), "True")
    js("document.querySelector('[data-m=edit]').click()"); key("Home"); click("play"); time.sleep(2); click("play"); f = text("tc"); print("     played two seconds to", f)
    expect("plays in real time", str("01:00:01:18" <= f <= "01:00:02:12"), "True")
    js("[...document.querySelectorAll('#list li')].find(l=>l.innerText.includes('K010C004')).click()"); time.sleep(.6); expect("says what is offline", text("names"), "Offline: K010C004_pickup.mov")
    js("document.querySelector('#list li:nth-child(1)').click()"); time.sleep(2.5); shot("wide")
    js("document.querySelectorAll('#seqlist input')[1].click()"); expect("one sequence can stay home", text("build"), "Build 1")
    click("build"); idle(); expect("builds the script", text("status"), "Script v001 is ready")
    goal("premiere"); click("build"); idle(); expect("an XML for Premiere", text("status"), "XML v001 is ready")
    goal("resolve"); click("build"); idle(); expect("a script for Resolve", text("status"), "The first lines of the .lua"); expect("with its files", str(sorted(f.split("_v001")[-1] for f in os.listdir(out + "/Teaser_v07_conform/Resolve/v001"))), "_import.lua")
    goal("movies"); shot("movies"); click("build"); time.sleep(.8); click("act"); idle(); expect("movies stop", text("status"), "Nothing was kept"); expect("and leave nothing", str(glob.glob(out + "/Teaser_v07_conform/Exports/*")), "[]")
    click("m-shots"); click("m-prores"); click("build"); idle(); idle(); expect("the edit as movies", text("status"), "Movies v001 are ready"); expect("in both kinds", str(sorted(f.split(".")[-1] for f in os.listdir(out + "/Teaser_v07_conform/Exports/v001"))), "['mov', 'mp4', 'txt']"); click("more")
    goal("prep")
    click("build"); time.sleep(.6); click("act"); idle(); expect("stops", text("status"), "Nothing was kept"); expect("leaves no half package", str(glob.glob(out + "/Teaser_v07_conform/Prep/*")), "[]")
    click("build"); idle(); expect("makes the package", text("status"), "Package v001 is ready"); expect("files", str(len(os.listdir(out + "/Teaser_v07_conform/Prep/v001"))), "7")
    js("document.querySelectorAll('#seqlist button')[1].click()"); idle(); expect("changes sequence", text("facts"), "00:00:10:20")
    expect("a file another sequence uses is not missing here", str("Missing" in text("chips")), "False")
    click("all"); click("build"); idle(); idle(); expect("both sequences in one package", text("status"), "Package v002 is ready")
    expect("a folder each", " ".join(sorted(os.listdir(out + "/Teaser_v07_conform/Prep/v002"))), "Teaser_v07 Teaser_v07_30s")
    goal("ae")
    drop("Teaser_v07.xml", "slip.xml"); expect("opens two files together", text("file") + ", " + text("ticked"), "2 edits, 4 of 4 sequences go out"); shot("two_files")
    drop("Teaser_v07.xml"); drop("footage"); drop("vfx"); time.sleep(1); expect("a second folder is new shots", text("shots"), "New shots vfx 22 of 36 replaced")
    row = lambda n: js("const r=document.querySelectorAll('#rows li')[arguments[0]];return r.innerText.replace(/\\s+/g,' ')", n)
    pick = lambda side, n, ctrl=False: js("document.querySelectorAll('#'+arguments[0]+' li')[arguments[1]].dispatchEvent(new MouseEvent('click',{bubbles:true,ctrlKey:arguments[2]}))", side, n, ctrl)
    pick("rows", 0); time.sleep(.6); expect("newest version", row(0), "A001C001_test_comp_v002.mov"); keep()
    js("document.querySelector('[data-m=orig]').click()"); time.sleep(.6); expect("the original is another picture", str(moved() > 5), "True"); js("document.querySelector('[data-m=split]').click()"); time.sleep(.6); expect("split against it", text("names"), "Edit Original"); shot("remap")
    # Color: the short and the full lists; then a whole folder is set, seen, and cleared.
    js("document.querySelector('[data-m=edit]').click()"); click("t-colors"); time.sleep(.6); keep(); n = lambda i: js("return document.querySelectorAll('#'+arguments[0]+' option').length", i)
    expect("color starts on ACES 2.0 SDR", text("color"), "ACES 2.0 SDR, Rec.1886 Rec.709"); expect("the lists are short", f"{n('look')} {n('space')}", "6 22"); shot("color")
    click("every"); expect("Show all opens them", str(n("look") > 60 and n("space") > 110), "True"); expect("with every ACES 1.x display", js("return document.getElementById('space').innerText+document.getElementById('space').textContent"), "ACES 1.0 - SDR Cinema (D60 sim on DCI), P3-DCI"); click("every")
    js("[...document.querySelectorAll('#spaces li.dir')].find(l=>l.innerText.startsWith('vfx')).click()"); js("document.getElementById('space').value='ARRI LogC4'"); click("say"); idle(); time.sleep(.8)
    expect("a folder can be set", text("spaces"), "ARRI LogC4, your choice for the folder"); expect("and the picture follows", str(moved() > 5), "True"); shot("color_set")
    click("every"); js("[...document.querySelectorAll('#spaces li.dir')].find(l=>l.innerText.startsWith('vfx')).click()"); js("document.getElementById('space').value='Linear D-Gamut'"); click("say"); idle(); click("every"); click("build"); idle(); expect("a space outside the short list is named", text("status"), "in Linear D-Gamut"); expect("and says what to do", text("status"), "Show all"); shot("color_short")
    click("every"); click("build"); idle(); expect("with the tick it builds", text("status"), "is ready"); click("every")
    js("const l=document.getElementById('look');l.value='Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video';l.onchange({target:l})"); idle(); expect("another view", text("color"), "ACES 1.0 SDR")
    js("const l=document.getElementById('look');l.selectedIndex=0;l.onchange({target:l})"); idle(); js("[...document.querySelectorAll('#spaces li.dir')].find(l=>l.innerText.startsWith('vfx')).click()"); click("unsay"); idle(); time.sleep(.8); expect("cleared, the same picture is back", str(moved()), "0"); click("t-remap"); time.sleep(.8); keep()
    js("document.querySelector('[data-m=edit]').click()"); js("const s=document.querySelector('#rows li select');s.value=s.options[1].value;s.dispatchEvent(new Event('change'))"); idle(); time.sleep(.6)
    expect("another version", row(0), "A001C001_test_comp_v001.mov"); expect("shows in the viewer", str(moved() > .3), "True")
    click("keep"); idle(); expect("back to the original", row(0), "Original, kept by hand")
    click("auto"); idle(); expect("by name again", row(0), "comp_v002.mov")
    pick("rows", 1, True); pick("files", 0); pick("files", 2, True); expect("two and two", text("swap") + str(js("return document.getElementById('swap').disabled")), "Replace 2 shotsFalse")
    click("swap"); idle(); expect("replaced in order", row(0) + row(1), "comp_v001.mov"); expect("both", row(1), "graded_v001.mov")
    pick("files", 0); pick("files", 1, True); pick("rows", 0); expect("one shot and two files is refused", str(js("return document.getElementById('swap').disabled")), "True")
    click("build"); idle(); expect("builds with the new shots", str("A001C001_test_comp_v001.mov" in open(sorted(glob.glob(out + "/Teaser_v07_conform/AfterEffects/*/*.jsx"))[-1]).read()), "True")
    click("shots-x"); idle(); expect("all original again", text("shots"), "Later: VFX, comps or graded")
    click("wide"); time.sleep(1); expect("goes small again", str("wide" in js("return document.getElementById('app').className")), "False")
finally:
    if s: req("DELETE", s)
    driver.terminate()
sys.exit(bad > 0)

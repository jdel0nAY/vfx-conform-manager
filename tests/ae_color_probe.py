"""Makes the script that puts After Effects' own OpenColorIO effects on the chart of tests/color_chart.py, with a small
config made for it, and renders it: one effect per clip into ACEScg, and the view on an adjustment layer on top.
Needs opencolorio==2.6.0. Usage: tests/ae_color_probe.py > tests/ae_color_probe.jsx"""
import csv, json, os, re, sys
import PyOpenColorIO as o
sys.argv = ["", "none"]; HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
FILES = eval(re.search(r"^FILES = (\{.*?\})$", open(HERE + "/color_chart.py").read(), re.S | re.M)[1])
TRUTH = list(csv.reader(open(HERE + "/../core/tests/fixtures/color_truth.csv"), delimiter=";"))
D = "Rec.1886 Rec.709 - Display"; OWN = "Graded for this view"
BASES = [("ACES 1.3 in OCIO 2.1", "studio-config-v1.0.0_aces-v1.3_ocio-v2.1", None), ("ACES 1.3 in OCIO 2.4", "studio-config-v2.2.0_aces-v1.3_ocio-v2.4", None),
         ("ACES 2.0 in OCIO 2.4", "studio-config-v4.0.0_aces-v2.0_ocio-v2.5", (2, 4)), ("ACES 2.0 in OCIO 2.5", "studio-config-v4.0.0_aces-v2.0_ocio-v2.5", None)]
def build(base, version):
    c = o.Config.CreateFromBuiltinConfig(base); view = next(v for v in c.getViews(D) if "SDR" in v)
    keep = {"ACES2065-1", "ACEScg", "ACEScct", "Raw"} | {c.getCanonicalName(s) for s in FILES if c.getCanonicalName(s)} | {c.getColorSpace(c.getRoleColorSpace(r)).getName() for r in c.getRoleNames()}
    for d in list(c.getDisplays()):
        for v in list(c.getViews(d)):
            if (d, v) != (D, view): c.removeDisplayView(d, v)
    c.setActiveDisplays(""); c.setActiveViews(""); c.setInactiveColorSpaces(""); keep |= {D}
    for n in list(c.getColorSpaceNames()):
        if n not in keep: c.removeColorSpace(n)
    graded = o.ColorSpace(name=OWN, family="Display")
    graded.setTransform(o.DisplayViewTransform(src="ACES2065-1", display=D, view=view, direction=o.TRANSFORM_DIR_INVERSE), o.COLORSPACE_DIR_TO_REFERENCE)
    c.addColorSpace(graded)
    rules = o.FileRules(); n = 0
    for space, (file, _) in FILES.items():
        ours = c.getCanonicalName(space) or (OWN if space == f"{D} | {view}" else "")
        if ours: rules.insertRule(n, file, ours, "*" + file.rsplit(".", 1)[0], "*"); n += 1
    rules.setDefaultRuleColorSpace("Raw"); c.setFileRules(rules)
    if version:
        # The same curve without the newer handling of negative values, which older libraries do not know.
        old = c.getColorSpace(D); old.setTransform(o.BuiltinTransform("DISPLAY - CIE-XYZ-D65_to_REC.1886-REC.709"), o.COLORSPACE_DIR_FROM_REFERENCE); c.addColorSpace(old)
        def plain(x):
            for k in list(x.getInterchangeAttributes()): x.setInterchangeAttribute(k, "")
            return x
        for n in list(c.getColorSpaceNames()): c.addColorSpace(plain(c.getColorSpace(n)))
        for n in list(c.getViewTransformNames()): c.addViewTransform(plain(c.getViewTransform(n)))
        for l in list(c.getLooks()): c.addLook(plain(l))
        c.setVersion(*version)
    c.validate(); text = c.serialize(); back = o.Config.CreateFromStream(text); back.validate()
    # The rules must pick the right space from a Windows or a Mac path, and give the official picture.
    for space, (file, _) in FILES.items():
        want = back.getCanonicalName(space) or (OWN if space == f"{D} | {view}" else "Raw")
        for path in ("D:\\chart\\media\\" + file, "/chart/media/" + file):
            got = back.getColorSpaceFromFilepath(path)[0]
            assert got == want, f"{path}: {got}, not {want}"
        if want == "Raw": print(f"  {view}: {file} stays Raw", file=sys.stderr); continue
        cpu = back.getProcessor(o.DisplayViewTransform(src=want, display=D, view=view)).getDefaultCPUProcessor()
        for row in TRUTH:
            if row[0] == space and row[1] == f"{D} | {view}":
                v = [float(x) for x in row[2:]]; out = cpu.applyRGB(v[:3])
                assert all(abs(x - y) < 1 / 1023 for x, y in zip(out, v[3:]) if 0 <= y <= 1), f"{file}: {out}, not {v[3:]}"
    spaces = {file: s for space, (file, _) in FILES.items() if (s := back.getCanonicalName(space) or (OWN if space == f"{D} | {view}" else ""))}
    return text, f"{D} | {view}", spaces
configs = []
for name, base, version in BASES:
    try: text, view, spaces = build(base, version); configs.append({"name": name, "view": view, "spaces": spaces, "text": text})
    except Exception as e: print(name, "left out:", e, file=sys.stderr)
order = [FILES[s][0] for s in dict.fromkeys(r[0] for r in TRUTH)]  # the order of the cuts in chart.edl
print("// Made by tests/ae_color_probe.py. Run in an empty project; it asks for the chart folder.\nvar PROBE = " + json.dumps({"files": order, "configs": configs}) + ";")
print(open(HERE + "/ae_color_probe_run.jsx").read(), end="")

"""Colours converted by the official OpenColorIO (pip install opencolorio==2.6.0), for core/tests/color.rs.
Usage: tests/make_color_truth.py > core/tests/fixtures/color_truth.csv"""
import PyOpenColorIO as o
CONFIGS = [o.Config.CreateFromBuiltinConfig(n) for n in ("studio-config-v4.0.0_aces-v2.0_ocio-v2.5", "studio-config-v2.2.0_aces-v1.3_ocio-v2.4")]
A2, A1 = "Rec.1886 Rec.709 - Display | ACES 2.0 - SDR 100 nits (Rec.709)", "Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video"
CHART = [(.18, .18, .18), (.02, .02, .02), (.9, .9, .9), (.12, .08, .06), (.4, .2, .15), (.05, .1, .3), (.1, .4, .1), (.5, .05, .04), (.7, .6, .05), (2., 1.6, 1.2)]
def step(src, dst):
    """One conversion, each side a colour space or `display | view`; display sides go through ACEScg."""
    def one(name, inverse):
        if " | " not in name:
            c = CONFIGS[0]
            return c.getProcessor(name, "ACEScg") if inverse else c.getProcessor("ACEScg", name)
        d, v = name.split(" | "); c = next(c for c in CONFIGS if d in c.getDisplays() and v in c.getViews(d))
        return c.getProcessor(o.DisplayViewTransform(src="ACEScg", display=d, view=v, direction=o.TRANSFORM_DIR_INVERSE if inverse else o.TRANSFORM_DIR_FORWARD))
    return [one(src, True).getDefaultCPUProcessor(), one(dst, False).getDefaultCPUProcessor()]
def run(ps, v):
    for p in ps: v = p.applyRGB(list(v))
    return v
spaces = ["ARRI LogC3 (EI800)", "ARRI LogC4", "S-Log3 S-Gamut3.Cine", "V-Log V-Gamut", "CanonLog3 CinemaGamut D55", "Log3G10 REDWideGamutRGB", "BMDFilm WideGamut Gen5", "DaVinci Intermediate WideGamut", "Apple Log", "ACEScct", "ACES2065-1", "Linear Rec.709 (sRGB)", "ACEScg", "S-Log3 S-Gamut3"]
rows = [(s, v) for s in spaces for v in (A2, A1)] + [("Rec.2100-PQ - Display | ACES 2.0 - HDR 1000 nits (Rec.2020)", A2), (A1, A2), (A2, A1), ("sRGB - Display | ACES 1.0 - SDR Video", A1)]
if __name__ == "__main__":
    for s, v in rows:
        enc = [CONFIGS[0].getProcessor("ACEScg", s).getDefaultCPUProcessor()] if " | " not in s else step("ACEScg", s)[1:]
        for c in CHART:
            i = run(enc, c)
            print(";".join([s, v] + ["%.9g" % x for x in list(i) + list(run(step(s, v), i))]))

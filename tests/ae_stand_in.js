// Runs a generated After Effects script against a small stand-in for the After Effects objects it uses,
// and answers "which file and which frame does the main comp show at frame f?".
// It is strict where After Effects is: unknown members throw. It is not After Effects; VERIFY.md has the real test.
const fs = require("fs"), vm = require("vm");

class Prop {
  constructor(value, isSpatial) { this.value = value; this.keys = []; this.isSpatial = !!isSpatial; }
  setSpatialAutoBezierAtKey(i) { this.keys[i - 1].auto = false; }
  setSpatialContinuousAtKey(i) { this.keys[i - 1].cont = false; }
  setSpatialTangentsAtKey(i, a, b) { if (a.length !== 3 || b.length !== 3) throw Error("position tangents have three numbers"); }
  get numKeys() { return this.keys.length; }
  setValue(v) { if (this.keys.length) throw Error("setValue on an animated property"); this.value = v; }
  setValueAtTime(t, v) { const k = this.keys.find(k => Math.abs(k.t - t) < 1e-6); if (k) k.v = v; else { this.keys.push({ t, v, type: "linear" }); this.keys.sort((a, b) => a.t - b.t); } }
  keyTime(i) { return this.keys[i - 1].t; }
  removeKey(i) { this.keys.splice(i - 1, 1); }
  setInterpolationTypeAtKey(i, t) { if (!this.keys[i - 1]) throw Error("no key " + i); this.keys[i - 1].type = t; }
  at(t) {
    const k = this.keys; if (!k.length) return this.value;
    if (t <= k[0].t) return k[0].v; if (t >= k[k.length - 1].t) return k[k.length - 1].v;
    const i = k.findIndex(x => x.t > t), a = k[i - 1], b = k[i]; if (a.type === "hold") return a.v;
    const u = (t - a.t) / (b.t - a.t), mix = (x, y) => x + (y - x) * u;
    return Array.isArray(a.v) ? a.v.map((x, n) => mix(x, b.v[n])) : mix(a.v, b.v);
  }
}
const strict = (o, what) => new Proxy(o, { get(t, k) { if (typeof k === "string" && !(k in t)) throw Error(`After Effects ${what} has no "${k}"`); return t[k]; } });

function run(file, exists = () => true, probe = () => ({ width: 640, height: 360, fps: 24, duration: 12.5 })) {
  const log = { alerts: [], undo: 0, items: [], open: null };
  const item = (o) => { const i = strict({ comment: "", parentFolder: null, solid: null, still: false, ...o }, o.type); log.items.push(i); return i; };
  const layerOf = (src, comp) => {
    const tr = { "ADBE Anchor Point": new Prop([src.width / 2, src.height / 2], true), "ADBE Position": new Prop([comp.width / 2, comp.height / 2], true), "ADBE Scale": new Prop([100, 100]), "ADBE Rotate Z": new Prop(0), "ADBE Opacity": new Prop(100) };
    const marker = new Prop(null), map = new Prop(0); let remap = false, start = 0, inP = 0, outP = src.duration;
    const l = { name: src.name, comment: "", source: src, width: src.width, height: src.height, enabled: true, guideLayer: false, locked: false, audioEnabled: true, hasAudio: false, canSetTimeRemapEnabled: !src.solid && !src.still,
      get timeRemapEnabled() { return remap; },
      set timeRemapEnabled(v) { remap = v; map.keys = [{ t: start, v: 0, type: "linear" }, { t: start + src.duration, v: src.duration, type: "linear" }]; },
      get startTime() { return start; }, set startTime(v) { inP += v - start; outP += v - start; map.keys.forEach(k => k.t += v - start); start = v; },
      get inPoint() { return inP; }, set inPoint(v) { inP = v; }, get outPoint() { return outP; },
      set outPoint(v) { outP = remap || src.solid || src.still ? v : Math.min(v, start + src.duration); },
      property(n) { if (n === "ADBE Transform Group") return strict({ property: k => { if (!tr[k]) throw Error("no property " + k); return tr[k]; } }, "group"); if (n === "ADBE Marker") return marker; if (n === "ADBE Time Remapping" && remap) return map; throw Error("no property " + n); },
      transform: tr, marker,
      sourceTime(t) { return remap ? map.at(t) : src.still ? 0 : t - start; } };
    comp.stack.unshift(l); return strict(l, "layer");
  };
  const comp = (name, width, height, par, duration, fps) => {
    if (!(duration > 0 && duration <= 10800) || !(fps >= 1 && fps <= 999)) throw Error("bad comp settings");
    const c = { type: "comp", name, width, height, duration, fps, stack: [], displayStartTime: 0, openInViewer() { log.open = this; } };
    c.layers = strict({ add: s => layerOf(s, c), addSolid: (color, n, w, h, p, d) => layerOf({ name: n, width: w, height: h, duration: d, solid: color }, c) }, "layers");
    return item(c);
  };
  const project = strict({ items: strict({ addFolder: name => item({ type: "folder", name }), addComp: comp }, "items"),
    importPlaceholder(name, width, height, fps, duration) { if (width < 4 || height < 4 || fps < 1 || fps > 99 || !(duration > 0 && duration <= 10800)) throw Error(`bad placeholder ${width}x${height} ${fps} ${duration}`); return item({ type: "footage", name, width, height, fps, duration, placeholder: true }); },
    importFile(o) { const p = probe(o.file.path); return item({ type: "footage", name: o.file.path.split("/").pop(), path: o.file.path, ...p, sequence: !!o.sequence, mainSource: { conformFrameRate: 0 } }); } }, "project");
  const world = { app: strict({ project, newProject() {}, beginUndoGroup() { log.undo++; }, endUndoGroup() { log.undo += 100; } }, "app"),
    File: function (p) { this.path = p; this.exists = exists(p); }, ImportOptions: function (f) { this.file = f; this.canImportAs = () => true; }, ImportAsType: { FOOTAGE: 1 },
    KeyframeInterpolationType: { HOLD: "hold", LINEAR: "linear" }, MarkerValue: function (t) { this.comment = t; }, alert: t => log.alerts.push(t) };
  vm.runInNewContext(fs.readFileSync(file, "utf8"), world);
  log.show = (c, f) => {
    const t = (f + 1e-7) / c.fps;
    for (const l of c.stack) if (l.enabled && !l.guideLayer && t >= l.inPoint - 1e-9 && t < l.outPoint - 1e-9) {
      if (l.source.type === "comp") { const r = log.show(l.source, Math.floor(l.sourceTime(t) * c.fps + 1e-3)); if (r) return r; continue; }
      return { name: l.source.name, frame: Math.floor(l.sourceTime(t) * l.source.fps + 1e-4), opacity: l.transform["ADBE Opacity"].at(t) };
    }
    return null;
  };
  return log;
}
module.exports = { run };

if (require.main === module) {
  const log = run(process.argv[2]), runs = JSON.parse(fs.readFileSync(process.env.VCM_RUNS || __dirname + "/truth.json")).runs;
  let bad = 0; const total = runs[runs.length - 1].to + 1, main = log.open;
  for (const r of runs) for (let f = r.from; f <= r.to; f++) {
    const s = log.show(main, f), want = r.start + Math.floor((f - r.from) * r.step);
    if (!s || s.name !== r.name || s.frame !== want) { if (bad++ < 10) console.log(`frame ${f}: ${s && s.name} ${s && s.frame}, should be ${r.name} ${want}`); }
  }
  const comps = log.items.filter(i => i.type === "comp"), refs = comps.filter(c => c.stack.some(l => l.guideLayer && !l.enabled && l.locked)).length, wanted = +(process.argv[3] || 0);
  if (wanted && (comps.length !== wanted || refs !== wanted)) { bad++; console.log(`${comps.length} comps and ${refs} references, should be ${wanted}`); }
  const footage = log.items.filter(i => "path" in i && !/_ref|REF_/.test(i.path)).map(i => i.path);
  if (new Set(footage).size !== footage.length) { bad++; console.log("a file was imported twice"); }
  const frames = Math.round(main.duration * main.fps);
  console.log(`After Effects stand-in: ${frames} frames (want ${total}), ${bad} wrong, ${main.stack.length} layers, undo ${log.undo === 101 ? "one step" : "BROKEN"}, alerts ${log.alerts.length}`);
  process.exit(bad || frames !== total || log.undo !== 101 || log.alerts.length ? 1 : 0);
}

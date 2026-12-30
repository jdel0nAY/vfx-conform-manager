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
  setValue(v) { change(); if (this.keys.length) throw Error("setValue on an animated property"); this.value = v; }
  setValueAtTime(t, v) { change(); const k = this.keys.find(k => Math.abs(k.t - t) < 1e-6); if (k) k.v = v; else { this.keys.push({ t, v, type: "linear" }); this.keys.sort((a, b) => a.t - b.t); } }
  keyTime(i) { return this.keys[i - 1].t; }
  keyValue(i) { return this.keys[i - 1].v; }
  get isTimeVarying() { return this.keys.length > 0; }
  valueAtTime(t, before) { if (typeof before !== "boolean") throw Error("valueAtTime wants two values"); return this.at(t); }
  get dimensionsSeparated() { return false; }
  removeKey(i) { this.keys.splice(i - 1, 1); }
  setInterpolationTypeAtKey(i, t) { if (!this.keys[i - 1]) throw Error("no key " + i); this.keys[i - 1].type = t; }
  at(t) {
    const k = this.keys; if (!k.length) return this.value;
    if (t <= k[0].t) return k[0].v; if (t >= k[k.length - 1].t) return k[k.length - 1].v;
    const i = k.findIndex(x => x.t > t), a = k[i - 1], b = k[i]; if (a.type === "hold") return a.v;
    let u = (t - a.t) / (b.t - a.t); if (a.type === "bezier") u = u * u * (3 - 2 * u); const mix = (x, y) => x + (y - x) * u;
    return Array.isArray(a.v) ? a.v.map((x, n) => mix(x, b.v[n])) : mix(a.v, b.v);
  }
}
class PlaceholderSource {} class CompItem {} class FootageItem {} class FileSource {} class SolidSource {}
const like = (Class, o) => Object.setPrototypeOf(o, Class.prototype);
// The OpenColorIO effects: menus of numbers that stay those of the first config of the session until the effect is reset.
let session = null;
const parse = file => {
  const t = fs.readFileSync(file, "utf8"), part = t.split(/^(\w+):/m), of = k => { const i = part.indexOf(k); return i < 0 ? "" : part[i + 1]; }, bare = s => s.trim().replace(/^["'](.*)["']$/, "$1");
  const spaces = ["colorspaces", "display_colorspaces"].flatMap(k => of(k).split(/^ +- !<ColorSpace>/m).slice(1).map(b => { const n = bare(/\bname: *([^\n]*)/.exec(b)[1]), f = /^ *family: *([^\n]*)/m.exec(b); return f && bare(f[1]) ? bare(f[1]) + "/" + n : n; }));
  const displays = {}; let d = null; for (const l of of("displays").split("\n")) { const a = /^  (\S.*):$/.exec(l), b = /name: ([^,]*),/.exec(l); if (a) displays[d = bare(a[1])] = []; else if (b) displays[d].push(bare(b[1])); }
  return { spaces: ["scene_linear: ACEScg", "(-", ...spaces], displays };
};
const ocio = (what, config) => {
  if (!config()) throw Error("no OpenColorIO config");
  if (!session) session = parse(config());
  let menus = session; const into = what.includes("Space"), v = {}, names = n => into || n === 1 ? menus.spaces : n === 2 ? Object.keys(menus.displays) : menus.displays[Object.keys(menus.displays)[v[2] - 1]];
  for (const n of into ? [1, 2] : [1, 2, 3]) v[n] = 1;
  const menu = n => strict({ get propertyParameters() { return names(n); }, get value() { return v[n]; }, setValue(x) { change(); v[n] = x; } }, "menu");
  // What counts is the number, in the config of the project.
  const real = n => { const now = parse(config()); return into || n === 1 ? now.spaces[v[n] - 1] : n === 2 ? Object.keys(now.displays)[v[2] - 1] : now.displays[Object.keys(now.displays)[v[2] - 1]][v[3] - 1]; };
  return { name: what, matchName: what, enabled: true, chosen: () => Object.keys(v).map(n => real(+n)), property(k) { if (k === (into ? 3 : 5)) return { setValue() { change(); menus = parse(config()); } }; const m = /-000(\d)$/.exec(k); if (!m || !(m[1] in v)) throw Error("no property " + k); return menu(+m[1]); } };
};
const group = (list, make) => ({ get numProperties() { return list.length; }, property: i => list[i - 1], addProperty(n) { change(); list.push(/^ADBE OCIO/.test(n) ? make(n) : { name: n, matchName: n, enabled: true }); return list[list.length - 1]; } });
let locked = false; // when set, any change to the project is an error
const change = () => { if (locked) throw Error("the script changed the project"); return true; };
const strict = (o, what, at) => new Proxy(o, { set(t, k, v) { change(); t[k] = v; return true; }, get(t, k) { if (at && /^\d+$/.test(String(k))) return at(+k); if (typeof k === "string" && !(k in t)) throw Error(`After Effects ${what} has no "${k}"`); return t[k]; } });

function run(file, exists = () => true, probe = () => ({ width: 640, height: 360, fps: 24, duration: 12.5 }), values = {}, extend = null) {
  const log = { alerts: [], undo: 0, items: [], open: null };
  const item = (o) => {
    change();
    Object.assign(o, { comment: "", parentFolder: null, id: log.items.length + 1 }); for (const k of ["solid", "still"]) if (!(k in o)) o[k] = null;
    if (o.type === "comp") like(CompItem, o);
    if (o.type === "footage") { like(FootageItem, o); o.footageMissing = !!o.placeholder; Object.defineProperty(o, "frameRate", { get: () => o.still ? 0 : o.fps }); o.mainSource = strict(like(o.placeholder ? PlaceholderSource : FileSource, { conformFrameRate: 0, nativeFrameRate: o.fps, isStill: !!o.still, missingFootagePath: "", file: o.path && { fsName: o.path } }), "source"); }
    if (o.type === "footage") o.replace = f => { change(); Object.assign(o, probe(f.path), { path: f.path, placeholder: false }); o.mainSource = strict(like(FileSource, { file: f, isStill: false }), "source"); };
    const i = strict(o, o.type); log.items.push(i); return i; };
  const layerOf = (src, comp) => {
    const tr = { "ADBE Anchor Point": new Prop([src.width / 2, src.height / 2], true), "ADBE Position": new Prop([comp.width / 2, comp.height / 2], true), "ADBE Scale": new Prop([100, 100]), "ADBE Rotate Z": new Prop(0), "ADBE Opacity": new Prop(100) };
    const marker = new Prop(null), map = new Prop(0), effects = group([], n => ocio(n, () => project.colorManagementSystem === 1 && project.ocioConfigurationFile)), masks = group([]); let stretch = 100, remap = false, start = 0, inP = 0, outP = src.duration;
    const l = { matchName: "ADBE AV Layer", parent: null, nullLayer: false, adjustmentLayer: false, threeDLayer: false, hasTrackMatte: false, solo: false, hasVideo: true, blendingMode: "NORMAL",
      get stretch() { return stretch; }, set stretch(v) { stretch = v; inP = start; outP = start + src.duration * v / 100; },
      name: src.name, comment: "", source: src, width: src.width, height: src.height, enabled: true, guideLayer: false, locked: false, audioEnabled: true, hasAudio: false, canSetTimeRemapEnabled: !src.solid && !src.still,
      get timeRemapEnabled() { return remap; },
      set timeRemapEnabled(v) { remap = v; map.keys = [{ t: start, v: 0, type: "linear" }, { t: start + src.duration, v: src.duration, type: "linear" }]; },
      get startTime() { return start; }, set startTime(v) { inP += v - start; outP += v - start; map.keys.forEach(k => k.t += v - start); start = v; },
      get inPoint() { return inP; }, set inPoint(v) { inP = v; }, get outPoint() { return outP; },
      set outPoint(v) { outP = remap || src.solid || src.still ? v : Math.min(v, Math.max(start, start + src.duration * stretch / 100)); },
      property(n) { if (n === "ADBE Effect Parade") return effects; if (n === "ADBE Mask Parade") return masks; if (n === "ADBE Transform Group") return strict({ property: k => { if (!tr[k]) throw Error("no property " + k); return tr[k]; } }, "group"); if (n === "ADBE Marker") return marker; if (n === "ADBE Time Remapping" && remap) return map; throw Error("no property " + n); },
      transform: tr, marker,
      sourceTime(t) { return remap ? map.at(t) : src.still ? 0 : (t - start) * 100 / stretch - (stretch < 0 ? 2e-5 : 0); } };
    const s = strict(l, "layer"); comp.stack.unshift(s); return s;
  };
  const comp = (name, width, height, par, duration, fps) => {
    if (!(duration > 0 && duration <= 10800) || !(fps >= 1 && fps <= 999)) throw Error("bad comp settings");
    const c = { type: "comp", name, width, height, duration, fps, stack: [], displayStartTime: 0, get frameRate() { return fps; }, get numLayers() { return this.stack.length; }, layer(i) { return this.stack[i - 1]; }, openInViewer() { log.open = this; } };
    c.layers = strict({ add: s => layerOf(s, c), addSolid: (color, n, w, h, p, d) => layerOf(like(FootageItem, { id: 1000 + c.stack.length, name: n, width: w, height: h, duration: d, frameRate: 0, footageMissing: false, solid: color, mainSource: like(SolidSource, { color, isStill: true }) }), c),
      addNull: d => { const l = layerOf({ name: "Null", width: 100, height: 100, duration: d, solid: [1, 1, 1] }, c); l.nullLayer = true; return l; } }, "layers");
    return item(c);
  };
  const project = strict({ bitsPerChannel: 8, colorManagementSystem: 0, ocioConfigurationFile: "ACES 1.2", workingSpace: "None", linearize: !!process.env.VCM_LINEAR, blendLinear: !!process.env.VCM_LINEAR, get linearizeWorkingSpace() { return this.linearize; }, set linearizeWorkingSpace(v) { this.linearize = v; }, get linearBlending() { return this.linearize || this.blendLinear; }, set linearBlending(v) { if (this.linearize) throw Error("greyed out"); this.blendLinear = v; }, selection: [], get activeItem() { return log.open; }, items: strict({ get length() { return log.items.length; }, addFolder: name => item({ type: "folder", name }), addComp: comp }, "items", i => log.items[i - 1]),
    importPlaceholder(name, width, height, fps, duration) { if (width < 4 || height < 4 || fps < 1 || fps > 99 || !(duration > 0 && duration <= 10800)) throw Error(`bad placeholder ${width}x${height} ${fps} ${duration}`); return item({ type: "footage", name, width, height, fps, duration, placeholder: true }); },
    importFile(o) { const p = probe(o.file.path); return item({ type: "footage", name: o.file.path.split("/").pop(), path: o.file.path, ...p, sequence: !!o.sequence }); } }, "project");
  const world = { app: strict({ project, newProject() {}, beginUndoGroup() { log.undo++; }, endUndoGroup() { log.undo += 100; } }, "app"),
    File: function (p) { this.path = p; this.exists = exists(p); }, ImportOptions: function (f) { this.file = f; this.canImportAs = () => true; }, ImportAsType: { FOOTAGE: 1 },
    KeyframeInterpolationType: { HOLD: "hold", LINEAR: "linear", BEZIER: "bezier" }, CompItem, FootageItem, FileSource, SolidSource,
    BlendingMode: strict(Object.fromEntries("NORMAL DARKEN MULTIPLY LIGHTEN SCREEN ADD OVERLAY SOFT_LIGHT HARD_LIGHT DIFFERENCE SUBTRACT".split(" ").map(n => [n, n])), "BlendingMode"), MarkerValue: function (t) { this.comment = t; }, alert: t => log.alerts.push(t), confirm: t => { log.asked = t; return log.answer !== false; } };
  world.PlaceholderSource = PlaceholderSource;
  world.File.prototype = { get fsName() { return this.path; }, read() { return fs.readFileSync(this.path, "utf8"); }, open(m) { this.text = ""; this.mode = m; return m === "w" || m === "r"; }, write(t) { this.text += t; return true; }, close() { if (this.mode === "w") fs.writeFileSync(this.path, this.text); } };
  // Another script in the same project, with values it can see.
  log.read = (script, values) => { Object.assign(world, values); locked = true; try { vm.runInContext(fs.readFileSync(script, "utf8"), world); } finally { locked = false; } };
  if (extend) extend(world, log, project);
  Object.assign(world, values); vm.createContext(world); vm.runInContext(fs.readFileSync(file, "utf8"), world);
  log.again = (script, answer) => { log.answer = answer; vm.runInContext(fs.readFileSync(script, "utf8"), world); };
  log.show = (c, f) => {
    const t = (f + 1e-7) / c.fps;
    for (const l of c.stack) if (l.enabled && !l.adjustmentLayer && !l.guideLayer && !l.nullLayer && (l.stretch < 0 ? t > l.outPoint + 1e-6 && t < l.inPoint - 1e-6 : t >= l.inPoint - 1e-9 && t < l.outPoint - 1e-9)) {
      if (l.source.type === "comp") { const r = log.show(l.source, Math.floor(l.sourceTime(t) * c.fps + 1e-3)); if (r) return r; continue; }
      return { name: l.source.name, frame: Math.floor(l.sourceTime(t) * l.source.fps + 1e-4), opacity: l.transform["ADBE Opacity"].at(t) };
    }
    return null;
  };
  return log;
}
module.exports = { run, newSession: () => session = null };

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
  // A new project that blends in linear light: switched off, and said.
  const said = process.env.VCM_LINEAR ? +(log.alerts.length === 1 && log.alerts[0].startsWith("The conform was built.\n\nThis project no longer blends")) : 0;
  if (process.env.VCM_LINEAR && !said) { bad++; console.log("linear blending: not switched off or not said"); }
  process.exit(bad || frames !== total || log.undo !== 101 || log.alerts.length !== said ? 1 : 0);
}

// tests/ae_run.jsx in the stand-in: its own checks run, and each "rendered" movie becomes the list of frames it would show.
// Usage: node tests/ae_run.js FOLDER   (made by tests/ae_run.sh make)
const fs = require("fs"), path = require("path"), vm = require("vm"), { run } = require("./ae_stand_in.js");
const home = path.resolve(process.argv[2]), shown = {};
const extend = (world, log, project) => {
  Object.defineProperty(project, "file", { value: null, configurable: true });
  const empty = () => { log.items.length = 0; log.open = null; Object.assign(log, { asked: null }); };
  let mark = 0, queue = [];
  const app = { project: new Proxy(project, { get(t, k) { return k === "close" ? empty : k === "renderQueue" ? render : t[k]; }, set(t, k, v) { t[k] = v; return true; } }), version: "stand-in", newProject: empty, beginUndoGroup() { mark = log.items.length; }, endUndoGroup() {}, executeCommand(n) { if (n === 16) log.items.length = mark; } };
  const render = { get numItems() { return queue.length; }, item: () => ({ remove: () => queue.pop() }), items: { add(c) { const om = { templates: ["Lossless with Alpha", "Lossless"], applyTemplate(t) { if (t !== "Lossless") throw Error("wrong template"); } }; queue.push({ c, om }); return { outputModule: () => om }; } },
    render() { const { c, om } = queue[0]; shown[path.basename(om.file.path, ".avi")] = Array.from({ length: Math.round(c.duration * c.fps) }, (_, f) => log.show(c, f)); fs.writeFileSync(om.file.path, ""); } };
  world.app = app; world.CloseOptions = { DO_NOT_SAVE_CHANGES: 1 };
  world.$ = { fileName: home + "/ae_run.jsx", global: null, evalFile: f => vm.runInContext(fs.readFileSync(f.path, "utf8"), world) };
  world.Folder = function (p) { this.path = p; this.exists = fs.existsSync(p); this.create = () => fs.mkdirSync(p); this.getFiles = w => fs.readdirSync(p).filter(n => n.endsWith(w.slice(1))).map(n => new world.File(p + "/" + n)); };
  world.File = function (p) { this.path = p; this.exists = fs.existsSync(p); };
  world.File.prototype = { get fsName() { return this.path; }, get parent() { return { fsName: path.dirname(this.path) }; }, read() { return fs.readFileSync(this.path, "utf8"); }, open(m) { this.mode = m; if (m === "w") fs.writeFileSync(this.path, ""); return true; }, write(t) { fs.appendFileSync(this.path, t); return true; }, writeln(t) { return this.write(t + "\n"); }, close() {} };
};
// The runner needs its own `$.global`, which is the world itself.
const first = path.join(home, ".start.jsx"); fs.writeFileSync(first, "$.global = this;");
const log = run(first, fs.existsSync, undefined, {}, extend);
fs.unlinkSync(first); log.again(home + "/ae_run.jsx", true);
const text = fs.readFileSync(home + "/ae/results.txt", "utf8"); let bad = 0; const wrong = t => { bad++; console.log(t); };
if (/^(FAIL|STOPPED|ALERT|QUESTION)/m.test(text) || !/^END$/m.test(text) || !/ 0 after/.test(text)) wrong(text);
const truth = JSON.parse(fs.readFileSync(__dirname + "/truth.json")).runs, swap = JSON.parse(fs.readFileSync(home + "/e2e/new/script.json")).runs;
for (const [movie, runs] of [["truth", truth], ["two_1", truth], ["two_2", truth], ["renders", swap]]) for (const r of runs) for (let f = r.from; f <= r.to; f++) {
  const s = (shown[movie] || [])[f]; if (!s || s.name !== r.name || s.frame !== r.start + Math.floor((f - r.from) * r.step)) { wrong(`${movie} frame ${f}: ${JSON.stringify(s)}`); break; }
}
(shown.edit || []).forEach((s, f) => { const y = shown.rebuilt[f]; if (!s || !y || s.name !== y.name || s.frame !== y.frame) wrong(`rebuilt frame ${f}`); });
if ((shown.edit || []).length !== 288 || (shown.chart || []).length !== 144) wrong("the edit or the chart is not whole");
fs.rmSync(home + "/ae", { recursive: true });
console.log(`After Effects run, in the stand-in: ${Object.keys(shown).length} movies, ${bad} wrong`); process.exit(bad ? 1 : 0);

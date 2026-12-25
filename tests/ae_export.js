// Saves an edit from the After Effects stand-in with export_edit.jsx, and compares it after a trip through vcm.
//   node ae_export.js save BUILD.jsx OUT.xml [MEDIA]     the comp that BUILD.jsx opens, as XML
//   node ae_export.js same MEDIA REBUILT.jsx             ae_edit.jsx against its rebuilt version, frame by frame
const { run } = require("./ae_stand_in.js"), path = require("path"), exporter = path.join(__dirname, "../adapters/aftereffects/export_edit.jsx");
const [what, a, b, media] = process.argv.slice(2);
const open = (file, m) => run(file, p => !p.endsWith(".xml"), undefined, { VCM_MEDIA: m });
if (what === "save") {
  const log = open(a, media), job = { comps: [log.open.name], out: b };
  log.read(exporter, { VCM_EXPORT: job });
  console.log(job.report);
} else {
  const old = open(path.join(__dirname, "ae_edit.jsx"), a), now = open(b), total = Math.round(old.open.duration * 24); let bad = 0;
  const fail = t => { if (bad++ < 12) console.log(t); };
  for (let f = 0; f < total; f++) {
    const x = old.show(old.open, f), y = now.show(now.open, f);
    if (!x || !y || x.name !== y.name || x.frame !== y.frame || Math.abs(x.opacity - y.opacity) > 0.3) fail(`frame ${f}: ${JSON.stringify(y)}, should be ${JSON.stringify(x)}`);
  }
  // By hand from ae_edit.jsx.
  for (const [f, want] of [[10, ["A001C001_test.mov", 20]], [58, ["B002C007_test.mov", 228]], [70, ["C003C002_test.mov", 64]], [96, ["B002C007_test.mov", 99]], [143, ["B002C007_test.mov", 52]], [144, ["B002C007_test.mov", 205]], [169, ["A001C001_test.mov", 150]], [200, ["A001C001_test.mov", 77]], [218, ["C003C002_test.mov", 63]], [250, ["B002C007_test.mov", 40]]]) {
    const y = now.show(now.open, f); if (!y || y.name !== want[0] || y.frame !== want[1]) fail(`by hand, frame ${f}: ${JSON.stringify(y)}, should be ${want}`);
  }
  const carried = now.open.stack.find(l => l.inPoint === 10), tr = carried.transform, near = (v, w) => v.every((n, i) => Math.abs(n - w[i]) < 0.6);
  if (!near(tr["ADBE Position"].at(252 / 24), [380, 180]) || !near(tr["ADBE Position"].at(270 / 24), [440, 180]) || !near(tr["ADBE Scale"].at(11), [50, 50])) fail("the parent's move is wrong: " + JSON.stringify([tr["ADBE Position"].keys, tr["ADBE Scale"].at(11)]));
  if (now.open.name !== "Edit café & co" || now.open.displayStartTime !== 3600) fail("name or start: " + now.open.name + " " + now.open.displayStartTime);
  console.log(`After Effects edit and back: ${total} frames, ${bad} wrong`); process.exit(bad ? 1 : 0);
}

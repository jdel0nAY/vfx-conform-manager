// The chart of tests/color_chart.py through the After Effects script, in the stand-in: does each clip get its own space,
// and each comp the view, also when After Effects still has the menus of an earlier config?
// Usage: node tests/ae_color.js CHART.json VIEW SHORT.jsx FULL.jsx
const fs = require("fs"), { run, newSession } = require("./ae_stand_in.js");
const [chart, view, short, full] = process.argv.slice(2), clips = JSON.parse(fs.readFileSync(chart)).clips, [display, look] = view.split(" | ");
const named = s => s.includes(" | ") ? `Graded ${s.replace(" - Display | ", " - ")}` : s;
let bad = 0; const wrong = t => { bad++; console.log(t); };
const effects = l => { const e = l.property("ADBE Effect Parade"); return Array.from({ length: e.numProperties }, (_, i) => e.property(i + 1).chosen().map(x => x && x.split("/").pop()).join(" > ")); };
function check(what, comp) {
  const layers = comp.stack.filter(l => !l.adjustmentLayer && !l.guideLayer), tops = comp.stack.filter(l => l.adjustmentLayer);
  if (layers.length !== clips.length) wrong(`${what}: ${layers.length} clips`);
  for (const l of layers) { const c = clips.find(c => c.file === l.source.name), got = effects(l).join(" + "), want = `${named(c.space)} > ACEScg`; if (got !== want) wrong(`${what}: ${c.file} is ${got}, should be ${want}`); }
  if (tops.length !== 1 || comp.stack[0] !== tops[0] || effects(tops[0]).join() !== `ACEScg > ${display} > ${look}`) wrong(`${what}: the view is ${tops.map(effects)}`);
}
const comps = log => log.items.filter(i => i.type === "comp");
for (const [what, first, second] of [["short", short, full], ["full", full, short]]) {
  newSession(); const log = run(first);
  check(what, comps(log)[0]); if (log.asked) wrong(`${what}: asked about an empty project`);
  const n = log.items.length; log.again(second, false);
  if (!log.asked || log.items.length !== n) wrong(`${what}: a no did not stop it`);
  // In a new project of the same session, with the other config.
  const other = run(second); check(`after ${what}`, comps(other)[0]);
  // Twice in one project with the same config: no question, both right.
  other.asked = null; other.again(second); if (other.asked) wrong("asked for its own config"); comps(other).forEach(c => check("again", c));
  for (const l of [log, other]) if (l.alerts.length) wrong(l.alerts.join("\n"));
}
console.log(`After Effects stand-in, color: ${clips.length} clips and the view, short and full config, ${bad} wrong`); process.exit(bad ? 1 : 0);

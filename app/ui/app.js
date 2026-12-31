"use strict";
{
const $ = id => document.getElementById(id);
const T = window.__TAURI__;
// `window.VCM` lets a demo page answer in place of the engine.
const call = window.VCM?.call || ((name, args) => T.core.invoke(name, args));
const app = $("app"), canvas = $("line"), g = canvas.getContext("2d");
const big = $("big"), b2 = big.getContext("2d"), LEFT = 34, RULER = 20, REF = 16;
const KINDS = { risky: "Risky", missing: "Missing", reference: "Reference", change: "Will change" };
const base = p => p.split(/[\\/]/).filter(Boolean).pop() || p;
let v = null, goal = "ae", filter = "", on = -1, busy = false, out = null, from = 0, span = 1, hover = null;
let ticks = new Set(), now = 0, wide = false, mode = "edit", against = "ref", panel = "checks", rowsOn = new Set(), filesOn = new Set(), spacesOn = new Set(), every = false, chose = false, anchor = {}, wipe = .5, playing = 0, epoch = 0;

const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
const colour = k => getComputedStyle(document.documentElement).getPropertyValue("--" + k).trim();

// ---- running things ----
function status(text, cls = "", act = "", done = null) {
  const s = $("status");
  s.className = text ? "live " + cls : "";
  s.firstElementChild.textContent = text;
  $("act").hidden = !act; $("act").textContent = act; $("act").onclick = done;
  s.lastElementChild.style.width = "0";
}
async function run(text, name, args, stoppable) {
  if (busy) return;
  busy = true; lock();
  // Quick things should not flash a message.
  const later = setTimeout(() => status(text, "", stoppable ? "Stop" : "", () => { $("act").disabled = true; call("stop"); }), 150);
  try { return await call(name, args); }
  catch (e) {
    clearTimeout(later);
    const stopped = String(e) === "stopped";
    if (app.classList.contains("empty")) { let p = document.querySelector("#start .bad") || $("start").appendChild(el("p", "bad")); p.textContent = e; }
    else status(stopped ? "Stopped. Nothing was kept." : "Could not finish: " + e, stopped ? "" : "bad", "Close", () => status(""));
  }
  finally { clearTimeout(later); busy = false; $("act").disabled = false; lock(); }
}
async function update(text, name, args, stoppable) {
  const r = await run(text, name, args, stoppable);
  if (r) { status(""); take(r); if (name === "open") await useFormat(); }
  // A set of movies can fail on the last one, and a config can lack a choice; show what did arrive.
  else if ((name === "set_reference" || name === "set_ocio") && v) { const w = await call("view").catch(() => null); if (w) take(w); }
}
// The production's settings from EGGZ (eggz-conform.json beside the edit): shot name and handles start from them.
async function useFormat() {
  const f = await call("format_file").catch(() => null);
  if (f?.prefix) $("prefix").value = f.prefix;
  if (f?.handles != null) $("handles").value = f.handles;
  if (f) status(`Format from EGGZ${f.egg ? `: ${f.egg}` : ""}. Shot names ${f.prefix || "SH"}_${String(f.step || 10).padStart(f.pad || 4, "0")}, ${f.handles ?? +$("handles").value} frames of handles.`, "", "Close", () => status(""));
}
function take(r) {
  const file = !v || v.path !== r.path, other = file || v.seq !== r.seq;
  v = r; epoch++;
  if (file) ticks = new Set(v.sequences.map((s, i) => i).filter(i => !v.sequences[i].nested && !v.sequences[i].empty));
  if (!ticks.size) ticks.add(v.seq);
  if (other) { stop(); rowsOn.clear(); }
  filesOn.clear(); spacesOn.clear(); chose = false; anchor = {};
  show(other);
}
const lock = () => { for (const id of ["open", "open0", "all", "media", "media-x", "shots", "shots-x", "keep", "auto", "again", "which", "ref", "ref-x", "color", "look", "ocio", "ocio-x", "target", "build", "fps", "wpx", "hpx", "same", "out"]) $(id).disabled = busy; document.querySelectorAll("#seqlist button,#seqlist input").forEach(b => b.disabled = busy || b.dataset.empty === "1"); document.querySelectorAll("#rows select").forEach(b => b.disabled = busy); if (!busy) counts(); canSwap(); canSay(); };
function progress(done, total) {
  if (!busy) return;
  $("status").lastElementChild.style.width = total > 0 ? Math.min(100, done / total * 100) + "%" : "0";
}

// ---- drawing the state ----
function show(fresh) {
  app.classList.remove("empty");
  if (fresh) { from = 0; span = v.frames; filter = ""; on = -1; now = 0; hover = null; }
  $("file").textContent = v.file; $("file").title = v.path;
  sequences();
  $("facts").textContent = `${v.size}   ${v.fps}   ${v.length}`;
  $("facts").title = `${v.format}, starts at ${v.start}, ${v.frames} frames`;
  $("guess").hidden = !v.rate_silent && !v.size_silent; $("g-fps").hidden = !v.rate_silent; $("g-size").hidden = !v.size_silent;
  const open = [v.size_silent && "size", v.rate_silent && "frame rate"].filter(Boolean).join(" or ");
  $("guess").firstElementChild.textContent = v.size_guessed || v.rate_guessed ? `This edit does not say its ${open}. Check:` : `Not in the edit itself, ${open === "size" || open === "frame rate" ? "set" : "both set"} here:`;
  guess();
  const f = v.footage_size; $("same").hidden = !f || f[0] === v.width && f[1] === v.height; $("same").textContent = f ? `Footage is ${f[0]}x${f[1]}` : ""; $("same").title = "Use the size of the footage";
  source("media", v.media && base(v.media.path), v.media?.path, "Camera files. Choose a folder", v.media && `${v.media.linked} of ${v.media.total} linked`, v.media?.linked === v.media?.total);
  const n = v.shots;
  source("shots", n && n.folders.map(base).join(", "), n?.folders.join("\n"), "Later: VFX, comps or graded", n && `${n.replaced} of ${n.rows.length} replaced`, n && !n.rows.some(r => r.state === "unclear" || r.state === "check"));
  if (!n) { if (panel === "remap") panel = "checks"; if (against === "orig") against = "ref"; }
  const r = v.reference;
  source("ref", r && base(r.path), r?.path, "Choose the editor's movie", r && (r.compared ? `${r.ok} of ${r.total} cuts match` : `runs at ${r.fps}`), r?.compared && r.ok === r.total);
  const c = v.color;
  source("color", brief(c.view), c.view, "", c.unknown ? `${c.unknown} unknown` : c.files.length ? "none unknown" : "", !c.unknown);
  where();
  if (!can(mode)) mode = "edit";
  thumbs.clear(); wanted.length = 0;
  list(); remap(); colors(); draw(); readout(); modes(); look();
}
function guess() {
  $("fps").value = [...$("fps").options].reduce((a, b) => Math.abs(b.value - v.rate) < Math.abs(a.value - v.rate) ? b : a).value;
  $("wpx").value = v.width; $("hpx").value = v.height;
}
function where() {
  const p = out || v.out, b = $("out"); b.title = p;
  b.firstElementChild.textContent = base(p); b.lastElementChild.textContent = "in " + p.slice(0, p.lastIndexOf(base(p))).replace(/(.)[\\/]$/, "$1");
}
function sequences() {
  const many = v.sequences.filter(s => !s.empty).length > 1;
  $("seqs").hidden = !many;
  if (!many) return;
  const files = new Set(v.sequences.map(s => s.file)).size > 1;
  const top = $("seqlist").scrollTop;
  $("seqlist").replaceChildren(...v.sequences.map((s, i) => {
    const li = el("li", i === v.seq ? "on" : ""), box = el("input"), b = el("button");
    box.type = "checkbox"; box.checked = ticks.has(i); box.setAttribute("aria-label", "Include " + s.name);
    box.onchange = () => { box.checked ? ticks.add(i) : ticks.delete(i); counts(); };
    const twin = files && v.sequences.some((o, n) => n !== i && o.name === s.name);
    b.append(el("b", "", s.name + (twin ? ", " + s.file : "") + (s.nested ? " (nested)" : "")));
    if (s.missing) b.append(el("span", "missing", s.missing + " missing"));
    if (s.risky) b.append(el("span", "risky", s.risky + " risky"));
    if (s.reference) b.append(el("span", "reference", s.off ? s.off + " off" : "matches"));
    b.append(el("span", "", s.empty ? "empty" : s.length));
    b.title = files ? s.file : s.name;
    b.onclick = () => i !== v.seq && update("Reading the sequence", "set_sequence", { seq: i });
    if (s.empty) box.dataset.empty = b.dataset.empty = "1", box.disabled = b.disabled = true;
    li.append(box, b); return li;
  }));
  $("seqlist").scrollTop = top; $("seqlist").querySelector(".on")?.scrollIntoView({ block: "nearest" });
  counts();
}
function counts() {
  if (!v) return;
  const main = v.sequences.map((s, i) => i).filter(i => !v.sequences[i].empty && !v.sequences[i].nested), n = ticks.size;
  $("all").checked = main.length > 0 && main.every(i => ticks.has(i)); $("all").indeterminate = n > 0 && !$("all").checked;
  $("ticked").textContent = `${n} of ${v.sequences.filter(s => !s.empty).length} sequences go out`;
  const many = v.sequences.filter(s => !s.empty).length > 1;
  $("target").value = goal; document.querySelectorAll(".movies").forEach(d => d.hidden = goal !== "movies"); $("build").textContent = many ? `Build ${n}` : "Build";
  $("build").disabled = busy || !n;
}
function source(id, name, path, hint, fact, good) {
  const b = $(id), [, text, state] = b.children;
  b.parentNode.classList.toggle("set", !!name);
  text.textContent = name || hint; b.title = path || ""; state.textContent = fact || ""; state.className = good ? "good" : "bad";
}
function list() {
  const n = {}; v.items.forEach(i => n[i.kind] = (n[i.kind] || 0) + 1);
  if (filter && !n[filter]) filter = "";
  $("chips").replaceChildren(...[["", `All ${v.items.length}`], ...Object.entries(KINDS).filter(([k]) => n[k]).map(([k, t]) => [k, `${t} ${n[k]}`])].map(([k, t]) => {
    const b = el("button", "", t); b.setAttribute("aria-pressed", filter === k); b.onclick = () => { filter = k; on = -1; list(); draw(); }; return b;
  }));
  $("chips").hidden = !v.items.length;
  const order = Object.keys(KINDS);
  const rows = v.items.map((i, n) => [i, n]).filter(([i]) => !filter || i.kind === filter).sort(([a], [b]) => order.indexOf(a.kind) - order.indexOf(b.kind) || a.frame - b.frame);
  $("list").replaceChildren(...rows.map(([i, n]) => {
    const li = el("li", i.kind + (i.tc ? " can" : "") + (n === on ? " on" : "")), at = el("div", "at", KINDS[i.kind]), body = el("div");
    if (i.tc) at.append(el("span", "tc", i.tc));
    body.append(el("div", "what", (i.clip ? i.clip + ": " : "") + i.what), el("small", "", i.action));
    li.append(at, body); li.tabIndex = 0; li.dataset.n = n;
    li.onclick = () => pick(n === on ? -1 : n);
    li.onkeydown = e => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); pick(n === on ? -1 : n); $("list").querySelector(`[data-n="${n}"]`)?.focus(); } };
    return li;
  }));
  if (!rows.length) $("list").append(el("li", "none", v.media || v.reference ? "Nothing to look at. Every shot comes through as it is." : "No problems found in the edit itself. Add the footage or the reference movie to check those too."));
}
function pick(n) {
  on = n;
  const i = v.items[n];
  if (i?.tc && (i.frame < from || i.frame > from + span)) from = Math.max(0, Math.min(v.frames - span, i.frame - span / 2));
  const top = $("list").scrollTop; list(); $("list").scrollTop = top;
  $("list").querySelector(".on")?.scrollIntoView({ block: "nearest" });
  hover = i?.tc ? clipAt(i.track - 1, i.frame) : null;
  if (i?.tc) go(i.frame); else { draw(); readout(); }
}

// ---- the small timeline ----
let W = 0, H = 0, row = 0;
function draw() {
  if (!v) return;
  if (wide) return drawBig();
  const ratio = devicePixelRatio || 1, count = v.tracks.length;
  W = canvas.clientWidth; row = count > 6 ? 8 : count > 3 ? 11 : 15; H = Math.max(30, Math.min(count, 10) * (row + 2)) + 7;
  canvas.style.height = H + "px"; canvas.width = Math.round(W * ratio); canvas.height = Math.round(H * ratio);
  g.setTransform(ratio, 0, 0, ratio, 0, 0);
  const x = f => (f - from) / span * W, fill = { ok: colour("clip"), change: colour("change"), risky: colour("risky") };
  v.tracks.slice(0, 10).forEach((clips, t) => {
    const y = top(t);
    for (const c of clips) {
      const a = Math.max(-2, x(c.cut)), b = Math.min(W + 2, x(c.to));
      if (b < 0 || a > W) continue;
      const w = Math.max(1, b - a - (b - a > 3 ? 1 : 0));
      g.globalAlpha = c.enabled ? (hover && hover !== c ? .72 : 1) : .25;
      if (c.state === "missing") { g.strokeStyle = colour("missing"); g.lineWidth = 1; w > 3 ? g.strokeRect(a + .5, y + .5, w - 1, row - 1) : (g.fillStyle = colour("missing"), g.fillRect(a, y, w, row)); }
      else { g.fillStyle = fill[c.state]; g.fillRect(a, y, w, row); }
    }
  });
  g.globalAlpha = 1;
  // Marks under the tracks: where the reference movie disagrees.
  g.fillStyle = colour("reference");
  v.items.filter(i => i.kind === "reference").forEach(i => g.fillRect(x(i.frame) - 1, H - 4, 2, 4));
  if (on >= 0 && v.items[on].tc) { g.fillStyle = colour("y"); g.fillRect(x(v.items[on].frame) - .75, 0, 1.5, H); }
}
const top = t => (Math.min(v.tracks.length, 10) - 1 - t) * (row + 2);
function clipAt(t, f) {
  const find = t => v.tracks[t]?.findLast(c => c.cut <= f && f < c.to);
  if (t >= 0) return find(t) || null;
  for (let i = v.tracks.length - 1; i >= 0; i--) { const c = find(i); if (c?.enabled) return c; }
  return null;
}
function under(e) {
  const b = canvas.getBoundingClientRect(), f = Math.floor(from + (e.clientX - b.left) / W * span), y = e.clientY - b.top;
  const t = Math.min(v.tracks.length, 10) - 1 - Math.floor(y / (row + 2));
  return clipAt(t, f) || clipAt(-1, f);
}
function readout() {
  if (!v) return;
  $("tc").textContent = tcAt(now);
  const top = clipAt(-1, now); $("under").textContent = top ? `${top.name}, ${top.to - top.cut} frames${top.source === top.name ? "" : ", " + top.source}` : "Nothing here";
  const c = hover, box = $("readout");
  if (!c) return box.replaceChildren(el("span", "", `${v.tracks.reduce((n, t) => n + t.length, 0)} clips on ${v.tracks.length} track${v.tracks.length === 1 ? "" : "s"}`), el("span", "", span < v.frames ? "Double-click to see it all" : ""));
  box.replaceChildren(el("b", "", c.name), el("span", "", c.tc), el("span", "", `${c.to - c.cut} f`));
  box.title = `${c.source}, source ${c.source_tc}`;
}
canvas.onpointermove = e => { if (!v || on >= 0) return; const c = under(e); if (c !== hover) { hover = c; draw(); readout(); } };
canvas.onpointerleave = () => { if (v && on < 0) { hover = null; draw(); readout(); } };
canvas.onclick = e => { const c = under(e); c ? select(c) : pick(-1); };
function select(c) {
  const t = v.tracks.findIndex(k => k.includes(c)) + 1;
  const n = v.items.findIndex(i => i.tc && i.frame === c.cut && (i.track === t || i.track === 0));
  if (n >= 0) { if (filter && v.items[n].kind !== filter) filter = ""; pick(n); } else { pick(-1); }
  if (v.shots) { const i = v.shots.rows.findIndex(r => r.track === t - 1 && r.clip === v.tracks[t - 1].indexOf(c)); if (i >= 0) { rowsOn = new Set([i]); remap(true); } }
  hover = c; go(c.cut);
}
canvas.ondblclick = big.ondblclick = () => { from = 0; span = v.frames; draw(); readout(); };
const wheel = e => {
  if (!v) return; e.preventDefault();
  if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) from += (e.deltaX || e.deltaY) / W * span;
  else { const left = wide ? LEFT : 0, at = Math.max(0, (e.clientX - (wide ? big : canvas).getBoundingClientRect().left - left) / (W - left)), f = from + at * span; span = Math.max(Math.min(24, v.frames), Math.min(v.frames, span * Math.exp(e.deltaY * .002))); from = f - at * span; }
  from = Math.max(0, Math.min(v.frames - span, from)); draw(); readout();
};
canvas.addEventListener("wheel", wheel, { passive: false }); $("big").addEventListener("wheel", wheel, { passive: false });
canvas.onkeydown = e => {
  const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key]; if (!step) return; e.preventDefault();
  const ids = v.items.map((i, n) => [i, n]).filter(([i]) => i.tc && (!filter || i.kind === filter)).sort(([a], [b]) => a.frame - b.frame).map(([, n]) => n);
  if (ids.length) pick(ids[(ids.indexOf(on) + step + ids.length) % ids.length]);
};

// ---- the big timeline ----
let thumbs = new Map(), wanted = [], fetching = 0;
const tcAt = f => {  // timecode of sequence frame f, as the engine counts it
  const n = v.nominal; let t = v.start_frame + f;
  if (v.drop) { const d = Math.round(n / 15), ten = n * 600 - d * 9, min = n * 60 - d, q = Math.floor(t / ten), r = t % ten; t += d * 9 * q + (r > d ? d * Math.floor((r - d) / min) : 0); }
  const p = x => String(x).padStart(2, "0");
  return `${p(Math.floor(t / n / 3600) % 24)}:${p(Math.floor(t / n / 60) % 60)}:${p(Math.floor(t / n) % 60)}${v.drop ? ";" : ":"}${p(t % n)}`;
};
const lane = () => v.tracks.length > 6 ? 26 : v.tracks.length > 3 ? 36 : 50;
const laneTop = t => RULER + (v.tracks.length - 1 - t) * (lane() + 3);
const bx = f => LEFT + (f - from) / span * (W - LEFT);
const bf = x => from + (x - LEFT) / (W - LEFT) * span;
function drawBig() {
  const ratio = devicePixelRatio || 1, h = lane(), n = v.tracks.length;
  W = big.clientWidth; H = RULER + n * (h + 3) + (v.reference ? REF + 3 : 0) + 6;
  if (!W) return;
  big.style.height = H + "px";
  if (big.width !== Math.round(W * ratio) || big.height !== Math.round(H * ratio)) { big.width = Math.round(W * ratio); big.height = Math.round(H * ratio); }
  b2.setTransform(ratio, 0, 0, ratio, 0, 0); b2.clearRect(0, 0, W, H);
  b2.font = '11px "Segoe UI Variable Text","Segoe UI",system-ui,sans-serif'; b2.textBaseline = "middle";
  const mute = colour("mute"), ink = colour("ink"), fill = { ok: colour("clip"), change: colour("change"), risky: colour("risky"), missing: colour("missing") };
  // Ruler: the smallest step whose labels have room.
  const steps = [1, 2, 5, 10, v.nominal, 2 * v.nominal, 5 * v.nominal, 10 * v.nominal, 30 * v.nominal, 60 * v.nominal, 300 * v.nominal, 600 * v.nominal, 3600 * v.nominal];
  const step = steps.find(s => s / span * (W - LEFT) > 84) || steps.at(-1), shift = v.start_frame % step;
  b2.fillStyle = mute;
  for (let f = Math.ceil((from + shift) / step) * step - shift; f <= from + span; f += step) { if (f < 0) continue; b2.fillRect(bx(f), RULER - 5, 1, 5); b2.fillText(tcAt(f), bx(f) + 4, RULER / 2 - 1); }
  wanted.length = 0;
  v.tracks.forEach((clips, t) => {
    const y = laneTop(t);
    b2.fillStyle = "#202023"; b2.fillRect(LEFT, y, W - LEFT, h);
    b2.fillStyle = mute; b2.fillText("V" + (t + 1), 10, y + h / 2);
    clips.forEach((c, i) => {
      const a = Math.max(LEFT - 1, bx(c.cut)), b = Math.min(W + 1, bx(c.to)); if (b <= LEFT || a >= W) return;
      const w = Math.max(1, b - a - (b - a > 3 ? 1 : 0));
      b2.save(); b2.beginPath(); b2.rect(Math.max(LEFT, a), y, w, h); b2.clip();
      b2.globalAlpha = c.enabled ? 1 : .3;
      b2.fillStyle = "#48484f"; b2.fillRect(a, y, w, h);
      const key = t + "/" + i, pic = thumbs.get(key), name = h > 30 ? 15 : h;
      if (w > 22 && h > 30 && !c.offline) { if (pic) b2.drawImage(pic, bx(c.cut) > LEFT ? a : a, y + name, pic.width * (h - name) / pic.height, h - name); else if (pic === undefined) wanted.push([t, i, key]); }
      // The state sits on a solid strip, so it reads over any picture.
      b2.fillStyle = fill[c.state]; b2.fillRect(a, y, w, h > 30 ? name : 3);
      if (w > 26) { b2.fillStyle = h > 30 && c.state !== "ok" ? "#17141d" : ink; b2.fillText(c.name, Math.max(a, LEFT) + 4, h > 30 ? y + name / 2 + .5 : y + h / 2 + 1); }
      if (c.new) { b2.fillStyle = colour("new"); b2.fillRect(a, y + h - 4, w, 4); }
      if (c === hover) { b2.strokeStyle = ink; b2.lineWidth = 2; b2.strokeRect(a + 1, y + 1, w - 2, h - 2); }
      b2.restore();
    });
  });
  if (v.reference) {
    const y = laneTop(0) + h + 3;
    b2.fillStyle = "#202023"; b2.fillRect(LEFT, y, W - LEFT, REF); b2.fillStyle = mute; b2.fillText("REF", 6, y + REF / 2);
    for (const [f, k] of v.marks) { if (f < from || f > from + span) continue; b2.fillStyle = k === "extra" ? "#66666e" : colour(k === "off" ? "y" : "reference"); k === "off" ? b2.fillRect(bx(f) - 1.5, y, 3, REF) : b2.fillRect(bx(f) - .5, y + (k === "extra" ? 5 : 0), 1, k === "extra" ? REF - 5 : REF); }
  }
  const x = bx(now);
  if (x >= LEFT - 1 && x <= W) { b2.fillStyle = colour("y"); b2.fillRect(x - .5, RULER - 8, 1.5, H); b2.beginPath(); b2.moveTo(x - 5, RULER - 12); b2.lineTo(x + 5, RULER - 12); b2.lineTo(x, RULER - 5); b2.fill(); }
  // Nearest to the playhead first.
  wanted.sort((p, q) => Math.abs(v.tracks[p[0]][p[1]].cut - now) - Math.abs(v.tracks[q[0]][q[1]].cut - now));
  if (!playing) fetchThumbs();
}
async function fetchThumbs() {
  if (fetching) return; fetching = 1;
  while (wanted.length && wide && !playing) {
    const [track, clip, key] = wanted.shift(), at = epoch;
    let pic = null;
    try { pic = pictures(await call("thumb", { seq: v.seq, track, clip }))[0] || null; } catch { /* the clip stays plain */ }
    if (at !== epoch) continue;
    thumbs.set(key, pic); later();
  }
  fetching = 0;
}
let due = 0; const later = () => { due ||= requestAnimationFrame(() => { due = 0; draw(); }); };

// ---- the viewer ----
function pictures(buffer) {
  const d = new DataView(buffer), list = [];
  for (let p = 0; p + 8 <= buffer.byteLength;) {
    const w = d.getUint32(p, true), h = d.getUint32(p + 4, true), c = el("canvas"); c.width = w; c.height = h;
    c.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(buffer, p + 8, w * h * 4), w, h), 0, 0);
    list.push(c); p += 8 + w * h * 4;
  }
  return list;
}
const picture = $("picture"), p2 = picture.getContext("2d");
let looking = false, again = false, last = { edit: null, ref: null };
// One request at a time; if the playhead moved meanwhile, only the newest place is asked for.
async function look() {
  if (!v || !wide) return;
  if (looking) { again = true; return; }
  looking = true;
  do {
    again = false;
    const at = epoch, two = mode === "split" || mode === "diff", edit = two || mode === "edit", original = mode === "orig" || two && against === "orig", reference = mode === "ref" || two && against === "ref";
    try {
      const list = pictures(await call("picture", { seq: v.seq, frame: now, width: Math.round($("screen").clientWidth * Math.min(devicePixelRatio || 1, 1.5)), edit, original, reference }));
      if (at === epoch) { last = { edit: edit ? list.shift() : null, ref: original || reference ? list.shift() || null : null }; $("nopic").textContent = ""; paint(); }
    } catch (e) { if (at === epoch) $("nopic").textContent = String(e); }
  } while (again && wide);
  looking = false;
}
function paint() {
  const a = last.edit || last.ref, box = $("screen"); if (!a) return;
  const k = Math.min(box.clientWidth / v.width, box.clientHeight / v.height), w = Math.round(v.width * k), h = Math.round(v.height * k), r = devicePixelRatio || 1;
  picture.style.width = w + "px"; picture.style.height = h + "px";
  if (picture.width !== Math.round(w * r) || picture.height !== Math.round(h * r)) { picture.width = Math.round(w * r); picture.height = Math.round(h * r); }
  const W = picture.width, H = picture.height; p2.globalCompositeOperation = "source-over"; p2.drawImage(a, 0, 0, W, H);
  if (mode === "diff" && last.ref) { p2.globalCompositeOperation = "difference"; p2.drawImage(last.ref, 0, 0, W, H); p2.globalCompositeOperation = "source-over"; }
  if (mode === "split" && last.ref) {
    const x = Math.round(W * wipe); p2.save(); p2.beginPath(); p2.rect(x, 0, W - x, H); p2.clip(); p2.drawImage(last.ref, 0, 0, W, H); p2.restore();
    p2.fillStyle = colour("y"); p2.fillRect(x - r / 2, 0, r, H);
  }
  const c = clipAt(-1, now), left = c?.offline ? "Offline: " + c.source : mode === "split" ? "Edit" : "", right = mode !== "split" ? "" : against === "orig" ? "Original" : "Reference";
  $("names").replaceChildren(el("span", "", left), el("span", "", right));
}
const can = m => m === "edit" || (m === "orig" ? !!v?.shots : m === "ref" ? !!v?.reference : !!(v?.shots || v?.reference));
function modes() {
  if (against === "ref" && !v?.reference && v?.shots) against = "orig";
  document.querySelectorAll("#modes button").forEach(b => { b.setAttribute("aria-pressed", b.dataset.m === mode); const two = b.dataset.m === "split" || b.dataset.m === "diff"; b.disabled = !can(b.dataset.m); b.title = b.disabled ? (b.dataset.m === "orig" ? "Add new shots first" : "Add the reference movie first") : two && v?.shots && v?.reference ? `Against the ${against === "orig" ? "original" : "reference"}. Click ${against === "orig" ? "Reference" : "Original"} first to compare with that` : ""; });
  $("screen").className = mode === "split" ? "split" : "";
}
document.querySelectorAll("#modes button").forEach(b => b.onclick = () => { mode = b.dataset.m; if (mode === "ref" || mode === "orig") against = mode; modes(); look(); });
picture.onpointerdown = picture.onpointermove = e => {
  if (mode !== "split" || !(e.buttons & 1)) return;
  const b = picture.getBoundingClientRect(); wipe = Math.max(0, Math.min(1, (e.clientX - b.left) / b.width)); paint();
};
function go(f) {
  now = Math.max(0, Math.min(v.frames - 1, Math.round(f)));
  if (wide && (now < from || now > from + span)) from = Math.max(0, Math.min(v.frames - span, now - span * .2));
  draw(); readout(); look();
}
function stop() { playing = 0; app.classList.remove("playing"); $("play").setAttribute("aria-label", "Play"); }
// Plays in real time and skips frames rather than fall behind.
async function play() {
  if (playing) { stop(); return draw(); }
  if (now >= v.frames - 1) now = 0;
  const me = playing = performance.now(), start = now; app.classList.add("playing"); $("play").setAttribute("aria-label", "Stop");
  while (playing === me) {
    const f = start + Math.floor((performance.now() - me) / 1000 * v.rate);
    if (f >= v.frames) { go(v.frames - 1); stop(); draw(); break; }
    if (f !== now) go(f);
    do await new Promise(requestAnimationFrame); while (looking && playing === me);
  }
}
const cuts = () => [...new Set([0, ...v.tracks.flat().map(c => c.cut)])].sort((a, b) => a - b);
const jump = d => { const c = cuts(), f = d > 0 ? c.find(f => f > now) : c.findLast(f => f < now); if (f != null) { stop(); on = -1; hover = clipAt(-1, f); go(f); } };
$("play").onclick = play; $("prev").onclick = () => jump(-1); $("next").onclick = () => jump(1);
function place(e, move) {
  const b = big.getBoundingClientRect(), y = e.clientY - b.top, f = bf(Math.max(LEFT, e.clientX - b.left));
  const t = v.tracks.findIndex((_, t) => y >= laneTop(t) && y < laneTop(t) + lane());
  if (!move && t >= 0) { const c = clipAt(t, Math.floor(f)); if (c) return select(c); }
  if (on >= 0) { on = -1; list(); }
  hover = clipAt(-1, Math.floor(f)); go(Math.floor(f));
}
big.onpointerdown = e => { if (!v) return; stop(); big.setPointerCapture(e.pointerId); place(e, e.clientY - big.getBoundingClientRect().top < RULER); };
let down = 0; big.addEventListener("pointerdown", e => down = e.clientX);
big.onpointermove = e => { if (e.buttons & 1 && Math.abs(e.clientX - down) > 3) { down = -1e6; place(e, true); } };
const size = new ResizeObserver(() => {
  const w = app.clientWidth >= 800;
  if (w !== wide) { wide = w; app.classList.toggle("wide", wide); $("wide").setAttribute("aria-pressed", wide); if (!wide) stop(); else if (v && on < 0) hover = clipAt(-1, now); look(); }
  draw(); readout(); paint();
}); size.observe(app); size.observe($("screen"));
$("wide").onclick = () => call("widen", { wide: !wide }).catch(e => status("Could not resize the window: " + e, "bad", "Close", () => status("")));
document.addEventListener("keydown", e => {
  if (!v || !wide || /^(INPUT|SELECT|BUTTON|LI)$/.test(e.target.tagName) && !(e.target.tagName === "BUTTON" && e.key.startsWith("Arrow"))) return;
  const act = { " ": play, ArrowLeft: () => { stop(); go(now - (e.shiftKey ? 10 : 1)); }, ArrowRight: () => { stop(); go(now + (e.shiftKey ? 10 : 1)); }, ArrowUp: () => jump(-1), ArrowDown: () => jump(1), Home: () => go(0), End: () => go(v.frames - 1) }[e.key];
  if (act) { e.preventDefault(); act(); }
});

// ---- new shots: the clips on one side, the files on the other ----
const WHICH = { all: ["All", () => true], new: ["Replaced", r => r.file != null], look: ["To check", r => r.state === "check" || r.state === "unclear"], original: ["Original", r => r.file == null] };
function tab(p) {
  panel = p;
  if (p === "remap") { if (can("orig")) against = "orig"; if (!wide) $("wide").click(); }
  remap(); colors(); modes(); if (mode === "split" || mode === "diff") look();
}
function remap(reveal) {
  const s = v?.shots, open = !!s && panel === "remap";
  $("tabs").hidden = !v; $("t-remap").hidden = !s; $("remap").hidden = !open; $("checks").hidden = panel !== "checks"; app.classList.toggle("remap", open);
  $("t-checks").setAttribute("aria-pressed", panel === "checks"); $("t-remap").setAttribute("aria-pressed", open);
  if (!s) return;
  const odd = s.rows.filter(WHICH.look[1]).length;
  $("t-remap").textContent = odd ? `Remap, ${odd} to check` : "Remap";
  if (!open) return;
  const which = $("which").value || "all";
  $("which").replaceChildren(...Object.entries(WHICH).map(([k, [t, f]]) => { const o = el("option", "", `${t} ${s.rows.filter(f).length}`); o.value = k; return o; })); $("which").value = which;
  const keep = [$("rows").scrollTop, $("files").scrollTop], chosen = [...rowsOn].map(i => s.rows[i]).filter(Boolean);
  const rows = s.rows.map((r, i) => [r, i]).filter(([r, i]) => WHICH[which][1](r) || rowsOn.has(i));
  $("rows").replaceChildren(...rows.map(([r, i]) => {
    const li = item(rowsOn, i, "s-" + r.state, rows.map(x => x[1]), "rows"), f = s.files[r.file], line = el("div", "two");
    li.append(el("b", "", r.name), el("span", "tc", r.tc));
    const now = el("span", "now", f ? f.label : r.state === "unclear" ? r.note : r.by_hand ? "Original, kept by hand" : "Original"); line.append(now);
    if (r.versions.length > 1) {
      const pick = el("select"); pick.setAttribute("aria-label", "Version for " + r.name);
      const twice = new Set(r.versions.map(n => s.files[n].version)).size < r.versions.length;
      pick.append(...r.versions.map(n => { const x = s.files[n], o = el("option", "", (x.version == null ? "no version" : "v" + String(x.version).padStart(3, "0")) + (twice ? " " + x.label.split(".").pop() : "")); o.value = n; return o; })); pick.value = r.file;
      pick.onclick = e => e.stopPropagation(); pick.onkeydown = e => e.stopPropagation(); pick.disabled = busy;
      pick.onchange = () => send([r], [s.files[pick.value].path]); line.append(pick);
    }
    li.append(line); li.title = `${r.plate}, ${r.frames} frames${r.note ? "\n" + r.note : ""}${r.by_hand && f ? "\nChosen by hand" : ""}`;
    if (r.state === "check") li.append(el("small", "", r.note));
    return li;
  }));
  if (!rows.length) $("rows").append(el("li", "none", "No shots here."));
  const text = $("find").value.trim().toLowerCase(), hints = new Set(chosen.flatMap(r => r.file != null ? [r.file] : r.could));
  const files = s.files.map((f, i) => [f, i]).filter(([f, i]) => f.label.toLowerCase().includes(text) || filesOn.has(i)).sort(([a], [b]) => a.label.localeCompare(b.label, undefined, { numeric: true }));
  $("files").replaceChildren(...files.map(([f, i]) => {
    const li = item(filesOn, i, hints.has(i) ? "hint" : "", files.map(x => x[1]), "files");
    li.append(el("b", "", f.label), el("span", "tc", `${f.frames} f`), el("div", "two", `${f.size}, ${f.used ? "on " + f.used + (f.used > 1 ? " shots" : " shot") : "not used"}`)); li.title = f.path;
    li.ondblclick = () => { filesOn = new Set([i]); swap(); };
    return li;
  }));
  if (!files.length) $("files").append(el("li", "none", "No file with that name."));
  [$("rows").scrollTop, $("files").scrollTop] = keep;
  if (reveal) { $("rows").querySelector(".on")?.scrollIntoView({ block: "nearest" }); $("files").querySelector(".hint")?.scrollIntoView({ block: "nearest" }); }
  canSwap();
}
// Click for one, Ctrl for more, Shift for a range.
function item(set, i, cls, shown, side) {
  const li = el("li", cls + (set.has(i) ? " on" : "")); li.tabIndex = 0; li.dataset.i = i; li.setAttribute("aria-selected", set.has(i)); li.setAttribute("role", "option");
  const choose = e => {
    if (e.shiftKey && shown.includes(anchor[side])) { const [a, b] = [shown.indexOf(anchor[side]), shown.indexOf(i)].sort((x, y) => x - y); set.clear(); shown.slice(a, b + 1).forEach(n => set.add(n)); }
    else { if (e.ctrlKey || e.metaKey) set.has(i) ? set.delete(i) : set.add(i); else { set.clear(); set.add(i); } anchor[side] = i; }
    if (side === "rows" && set.has(i)) { const r = v.shots.rows[i]; hover = v.tracks[r.track][r.clip]; stop(); go(r.cut); }
    side === "spaces" ? colors() : remap(side === "rows"); $(side).querySelector(`[data-i="${i}"]`)?.focus();
  };
  li.onclick = e => { if (e.detail < 2) choose(e); };
  li.onkeydown = e => {
    if (e.key === "Enter" || e.key === " ") { e.preventDefault(); choose(e); }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); e.stopPropagation(); const n = shown[shown.indexOf(i) + (e.key === "ArrowDown" ? 1 : -1)]; $(side).querySelector(`[data-i="${n}"]`)?.click(); }
  };
  return li;
}
function canSwap() {
  const a = rowsOn.size, b = filesOn.size, ok = !!v?.shots && a > 0 && b > 0 && (b === 1 || a === b);
  $("swap").disabled = busy || !ok; $("keep").disabled = $("auto").disabled = busy || !a;
  $("swap").textContent = a > 1 ? `Replace ${a} shots` : "Replace";
  $("swap").title = ok ? "" : !a ? "Pick a shot in the edit" : !b ? "Pick a new file" : `${a} shots and ${b} files: pick as many files as shots`;
}
// In the order they are listed.
const send = (rows, files, original = false) => update("Replacing", "remap", { clips: rows.map(r => [r.track, r.clip]), files, original });
const picked = () => [...rowsOn].sort((a, b) => a - b).map(i => v.shots.rows[i]);
const swap = () => { canSwap(); if (!$("swap").disabled) send(picked(), [...$("files").querySelectorAll(".on")].map(l => v.shots.files[l.dataset.i].path)); };
const setShots = folders => update("Reading the new shots", "set_shots", { paths: folders, handles: +$("handles").value || 0 }, true);
const addShots = async p => { p = await some(p, "folder"); if (!p.length) return; const had = v.shots; await setShots([...new Set([...(had?.folders || []), ...p])]); if (!had && v.shots) {
  tab("remap");
  // The camera files dropped on the wrong row look like new shots.
  if (!v.media) status("Added as new shots over the footage. Are these the camera files?", "", "Use as footage", async () => { await setShots([]); await setMedia(p[0]); });
} };
$("t-checks").onclick = () => tab("checks"); $("t-remap").onclick = () => tab("remap"); $("t-colors").onclick = $("color").onclick = () => tab("colors");
$("which").onchange = () => { rowsOn.clear(); remap(); }; $("find").oninput = () => remap();
$("swap").onclick = swap; $("keep").onclick = () => send(picked(), [], true); $("auto").onclick = () => send(picked(), []);
$("again").onclick = () => setShots(v.shots.folders);
$("shots").onclick = () => addShots(); $("shots-x").onclick = () => setShots([]);

// ---- color ----
// "Display | View" the short way round: what it looks like, then where.
const brief = id => id.includes(" | ") ? `${id.split(" | ")[1].replace("ACES 2.0 - SDR 100 nits (Rec.709)", "ACES 2.0 SDR").replace("ACES 1.0 - SDR Video", "ACES 1.0 SDR")}, ${id.split(" | ")[0].replace(" - Display", "")}` : id;
function menu(id, entries, value) {
  const groups = new Map(), before = $(id).value;
  entries.filter(e => every || e.short || e.id === value).forEach(e => { if (!groups.has(e.group)) { const g = el("optgroup"); g.label = e.group; groups.set(e.group, g); } const o = el("option", "", brief(e.id)); o.value = o.title = e.id; groups.get(e.group).append(o); });
  $(id).replaceChildren(...groups.values()); $(id).value = value ?? before; if ($(id).selectedIndex < 0) $(id).selectedIndex = 0;
}
// The menus show the short name; the full one is what After Effects lists.
const full = id => { const t = $(id).value; $(id).title = t; $(id + "-full").textContent = t.includes(" | ") ? t : ""; };
// One row per folder, its files under it; what nobody knows comes first.
function places() {
  const dirs = new Map(); v.color.files.forEach(f => { if (!dirs.has(f.folder)) dirs.set(f.folder, []); dirs.get(f.folder).push(f); });
  const ask = f => !f.space;
  return [...dirs].sort(([, a], [, b]) => b.some(ask) - a.some(ask)).flatMap(([folder, files]) => [{ dir: true, path: folder, files }, ...files.sort((a, b) => ask(b) - ask(a))]);
}
function colors() {
  const open = !!v && panel === "colors"; $("colors").hidden = !open; $("t-colors").setAttribute("aria-pressed", open); if (!v) return;
  $("t-colors").textContent = v.color.unknown ? `Color, ${v.color.unknown} unknown` : "Color";
  if (!open) return;
  const c = v.color, rows = places(), top = $("spaces").scrollTop;
  menu("look", c.views, c.view); full("look");
  $("ocio").textContent = c.config ? base(c.config) : "Built-in ACES"; $("ocio").title = c.config || "ACES 2.0 and ACES 1.3. Click to use the show's own OpenColorIO config"; $("ocio-x").hidden = !c.config;
  $("spaces").replaceChildren(...rows.map((r, i) => {
    const files = r.files || [r], ask = files.some(f => !f.space), li = item(spacesOn, i, (r.dir ? "dir" : "") + (ask ? " ask" : ""), rows.map((_, n) => n), "spaces");
    if (r.dir) li.append(el("b", "", base(r.path) || "Files"), el("span", "", `${files.length} file${files.length === 1 ? "" : "s"}`));
    else li.append(el("b", "", r.name), el("span", "", [r.movie && "reference", !r.space && "unknown"].filter(Boolean).join(", ")), el("div", "", r.space ? `${r.space}, ${r.why}` : `Shown as it is: ${r.why}`));
    li.title = r.path; return li;
  }));
  if (!rows.length) $("spaces").append(el("li", "none", "Add the footage to see what color each file is in."));
  $("spaces").scrollTop = top;
  // Offer what the picked files hint at, or have now.
  const one = [...new Set(pickedPlaces().flatMap(r => r.files || [r]).map(f => f.space || f.hint))];
  menu("space", c.spaces, chose ? $("space").value : one.length === 1 && one[0] || undefined); full("space"); canSay();
}
const pickedPlaces = () => { const rows = v ? places() : []; return [...spacesOn].map(i => rows[i]).filter(Boolean); };
function canSay() {
  const n = v ? pickedPlaces() : [];
  $("say").disabled = $("space").disabled = busy || !n.length; $("say").title = n.length ? "" : "Pick files or a folder first";
  $("unsay").disabled = busy || !n.some(r => (r.files || [r]).some(f => f.by_hand));
}
const say = space => update("Setting the color", "set_space", { places: pickedPlaces().map(r => r.path), space });
const setOcio = async p => { p = await some(p, "ocio"); if (p.length) await update("Reading the config", "set_ocio", { path: p[0] }); };
$("space").onchange = () => { chose = true; full("space"); };
$("every").onchange = e => { every = e.target.checked; colors(); };
$("look").onchange = e => update("Changing the view", "set_look", { view: e.target.value });
$("say").onclick = () => say($("space").value); $("unsay").onclick = () => say(null);
$("ocio").onclick = () => setOcio(); $("ocio-x").onclick = () => update("Back to the built-in config", "set_ocio", { path: null });

// ---- buttons ----
const some = async (p, what) => p ? [p].flat() : await call("pick", { what });
const openEdit = async p => { p = await some(p, "edit"); if (p.length) { out = null; await update("Reading the edit", "open", { paths: p }); } };
const setMedia = async p => { p = await some(p, "folder"); if (p.length) await update("Looking for the footage", "set_media", { path: p[0] }); };
const setRef = async p => { p = await some(p, "movie"); if (p.length) await update("Comparing with the edit", "set_reference", { paths: p, top: +$("top").value || 0, bottom: +$("bottom").value || 0 }, true); };
$("open").onclick = $("open0").onclick = () => openEdit();
$("all").onchange = e => { ticks = new Set(e.target.checked ? v.sequences.map((s, i) => i).filter(i => !v.sequences[i].empty && !v.sequences[i].nested) : []); sequences(); };
$("media").onclick = () => setMedia();
$("ref").onclick = () => setRef();
$("media-x").onclick = () => update("Going offline", "set_media", { path: null });
$("ref-x").onclick = () => update("Removing the movie", "set_reference", { paths: [], top: 0, bottom: 0 });
// What was refused or stopped goes back to what the edit has.
const known = async (fps, size) => { await update("Reading the edit again", "set_known", { fps, size }, true); guess(); };
$("fps").onchange = () => known(+$("fps").value, null);
$("wpx").onchange = $("hpx").onchange = () => { const s = [Math.round(+$("wpx").value), Math.round(+$("hpx").value)]; s[0] > 0 && s[1] > 0 ? known(null, s) : guess(); };
$("same").onclick = () => known(null, v.footage_size);
$("top").onchange = $("bottom").onchange = () => v?.reference && setRef(v.reference.path);
$("handles").onchange = () => v?.shots && setShots(v.shots.folders);
$("out").onclick = async () => { const [p] = await call("pick", { what: "folder" }); if (p) { out = p; where(); } };
$("more").onclick = e => { const o = $("options"); o.hidden = !o.hidden; e.currentTarget.setAttribute("aria-expanded", !o.hidden); };
const chosen = () => [...ticks].sort((a, b) => a - b);
const wrote = (r, text) => r && status(text.replace("#", r.version), "done", "Show", () => call("show_last").catch(e => status("Could not open the folder: " + e, "bad", "Close", () => status(""))));
// What comes out. Each app has its own risks, so the checks follow it; packages and movies carry what an XML does.
$("target").onchange = async e => {
  goal = e.target.value; counts();
  if (goal === "movies" && $("options").hidden) $("more").click();
  await update("Checking", "set_app", { target: ["prep", "movies"].includes(goal) ? "resolve" : goal });
};
const READY = { ae: "Script # is ready. In After Effects: File > Scripts > Run Script File.", premiere: "XML # is ready. In Premiere: File > Import.", resolve: "Script # is ready. The first lines of the .lua say how to run it in Resolve.", prep: "Package # is ready.", movies: "Movies # are ready." };
$("build").onclick = async () => {
  const what = goal, all = { seqs: chosen(), out }, named = { ...all, prefix: $("prefix").value || "SH", handles: +$("handles").value || 0 }, on = id => $(id).checked;
  const r = what === "prep" ? await run("Making the package and reference movies", "build_prep", named, true)
    : what === "movies" ? await run("Writing the movies", "build_movies", { ...named, stringout: on("m-edit"), shots: on("m-shots"), h264: on("m-h264"), prores: on("m-prores") }, true)
    : await run("Writing the files", "build", { ...all, target: what, every });
  wrote(r, READY[what]);
};

// ---- drops: an edit opens, a movie is the reference, a folder is the footage and the next one new shots ----
async function drop(paths, at) {
  const over = at && document.elementFromPoint(at.x / (devicePixelRatio || 1), at.y / (devicePixelRatio || 1))?.closest(".src")?.firstElementChild.id;
  const edits = paths.filter(p => /\.(edl|xml|fcpxml|aaf|otio|prproj|aepx?)$/i.test(p)), movies = paths.filter(p => /\.(mov|mp4|mxf|m4v|avi|mkv)$/i.test(p));
  if (edits.length) await openEdit(edits);
  if (!v) return;
  for (const p of paths) if (!edits.includes(p) && !movies.includes(p) && await call("is_folder", { path: p })) await (over === "shots" || over !== "media" && v.media ? addShots(p) : setMedia(p));
  if (movies.length) await setRef(movies);
}
if (T) {
  call("first").then(p => p.length && openEdit(p));
  T.event.listen("progress", e => progress(...e.payload));
  T.webview.getCurrentWebview().onDragDropEvent(e => {
    app.classList.toggle("over", e.payload.type === "enter" || e.payload.type === "over");
    if (e.payload.type === "drop") drop(e.payload.paths, e.payload.position);
  });
}
window.VCM?.ready?.({ openEdit, setMedia, setRef, addShots, tab, progress, empty: () => !v });
}

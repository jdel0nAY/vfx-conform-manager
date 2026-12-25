"use strict";
{
const $ = id => document.getElementById(id);
const T = window.__TAURI__;
// `window.VCM` lets a demo page answer in place of the engine.
const call = window.VCM?.call || ((name, args) => T.core.invoke(name, args));
const app = $("app"), canvas = $("line"), g = canvas.getContext("2d");
const KINDS = { risky: "Risky", missing: "Missing", reference: "Reference", change: "Will change" };
const base = p => p.split(/[\\/]/).filter(Boolean).pop() || p;
let v = null, filter = "", on = -1, busy = false, out = null, from = 0, span = 1, hover = null;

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
  if (r) { status(""); const other = !v || v.path !== r.path || v.seq !== r.seq; v = r; show(other); }
}
const lock = () => { for (const id of ["open", "open0", "seq", "media", "media-x", "ref", "ref-x", "ae", "prep", "setfps", "out"]) $(id).disabled = busy; };
function progress(done, total) {
  if (!busy) return;
  $("status").lastElementChild.style.width = total > 0 ? Math.min(100, done / total * 100) + "%" : "0";
}

// ---- drawing the state ----
function show(fresh) {
  app.classList.remove("empty");
  if (fresh) { from = 0; span = v.frames; filter = ""; on = -1; }
  $("file").textContent = v.file; $("file").title = v.path;
  $("seq").replaceChildren(...v.sequences.map((s, i) => { const o = el("option", "", s.name + (s.nested ? " (nested)" : "")); o.value = i; o.disabled = s.empty; return o; }));
  $("seq").value = v.seq;
  $("facts").textContent = `${v.size}  ${v.fps}  ${v.length}`;
  $("facts").title = `${v.format}, starts at ${v.start}, ${v.frames} frames`;
  $("guess").hidden = !v.rate_guessed;
  source("media", v.media && base(v.media.path), v.media?.path, "Offline. Choose a folder", v.media && `${v.media.linked} of ${v.media.total} linked`, v.media?.linked === v.media?.total);
  const r = v.reference;
  source("ref", r && base(r.path), r?.path, "Choose the editor's movie", r && (r.compared ? `${r.ok} of ${r.total} cuts match` : `runs at ${r.fps}`), r?.compared && r.ok === r.total);
  $("out").textContent = "\u200e" + (out || v.out); $("out").title = out || v.out;
  list(); draw(); readout();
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
  hover = i?.tc ? clipAt(i.track - 1, i.frame) : null; draw(); readout();
}

// ---- the small timeline ----
let W = 0, H = 0, row = 0;
function draw() {
  if (!v) return;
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
  const c = hover, box = $("readout");
  if (!c) return box.replaceChildren(el("span", "", `${v.tracks.reduce((n, t) => n + t.length, 0)} clips on ${v.tracks.length} track${v.tracks.length === 1 ? "" : "s"}`), el("span", "", span < v.frames ? "Double-click to see it all" : ""));
  box.replaceChildren(el("b", "", c.name), el("span", "", c.tc), el("span", "", `${c.to - c.cut} f`));
  box.title = `${c.source}, source ${c.source_tc}`;
}
canvas.onpointermove = e => { if (!v || on >= 0) return; const c = under(e); if (c !== hover) { hover = c; draw(); readout(); } };
canvas.onpointerleave = () => { if (v && on < 0) { hover = null; draw(); readout(); } };
canvas.onclick = e => {
  const c = under(e); if (!c) return pick(-1);
  const t = v.tracks.findIndex(k => k.includes(c)) + 1;
  const n = v.items.findIndex(i => i.tc && i.frame === c.cut && (i.track === t || i.track === 0));
  if (n >= 0) { if (filter && v.items[n].kind !== filter) filter = ""; pick(n); } else { pick(-1); hover = c; draw(); readout(); }
};
canvas.ondblclick = () => { from = 0; span = v.frames; draw(); readout(); };
canvas.addEventListener("wheel", e => {
  if (!v) return; e.preventDefault();
  if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) from += (e.deltaX || e.deltaY) / W * span;
  else { const at = (e.clientX - canvas.getBoundingClientRect().left) / W, f = from + at * span; span = Math.max(Math.min(24, v.frames), Math.min(v.frames, span * Math.exp(e.deltaY * .002))); from = f - at * span; }
  from = Math.max(0, Math.min(v.frames - span, from)); draw(); readout();
}, { passive: false });
canvas.onkeydown = e => {
  const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key]; if (!step) return; e.preventDefault();
  const ids = v.items.map((i, n) => [i, n]).filter(([i]) => i.tc && (!filter || i.kind === filter)).sort(([a], [b]) => a.frame - b.frame).map(([, n]) => n);
  if (ids.length) pick(ids[(ids.indexOf(on) + step + ids.length) % ids.length]);
};
const size = new ResizeObserver(draw); size.observe(canvas);

// ---- buttons ----
const openEdit = async p => { p ??= await call("pick", { what: "edit" }); if (p) { out = null; await update("Reading the edit", "open", { path: p }); } };
const setMedia = async p => { p ??= await call("pick", { what: "folder" }); if (p) await update("Looking for the footage", "set_media", { path: p }); };
const setRef = async p => { p ??= await call("pick", { what: "movie" }); if (p) await update("Comparing the movie with the edit", "set_reference", { path: p, top: +$("top").value || 0, bottom: +$("bottom").value || 0 }, true); };
$("open").onclick = $("open0").onclick = () => openEdit();
$("seq").onchange = e => update("Reading the sequence", "set_sequence", { seq: +e.target.value });
$("media").onclick = () => setMedia();
$("ref").onclick = () => setRef();
$("media-x").onclick = () => update("Going offline", "set_media", { path: null });
$("ref-x").onclick = () => update("Removing the movie", "set_reference", { path: null, top: 0, bottom: 0 });
$("setfps").onclick = () => update("Reading the edit again", "set_rate", { fps: +$("fps").value });
$("top").onchange = $("bottom").onchange = () => v?.reference && setRef(v.reference.path);
$("out").onclick = async () => { const p = await call("pick", { what: "folder" }); if (p) { out = p; $("out").textContent = "\u200e" + p; $("out").title = p; } };
$("more").onclick = e => { const o = $("options"); o.hidden = !o.hidden; e.currentTarget.setAttribute("aria-expanded", !o.hidden); };
const wrote = (r, text) => r && status(text.replace("#", r.version), "done", "Show", () => call("show_last").catch(e => status("Could not open the folder: " + e, "bad", "Close", () => status(""))));
$("ae").onclick = async () => wrote(await run("Writing the script", "build_ae", { out }), "Script # is ready. In After Effects: File > Scripts > Run Script File.");
$("prep").onclick = async () => wrote(await run("Making the package and reference movies", "build_prep", { out, prefix: $("prefix").value || "SH", handles: +$("handles").value || 0 }, true), "Package # is ready.");

// ---- drops: an edit opens, a movie is the reference, a folder is the footage ----
async function drop(paths) {
  for (const p of paths) {
    if (/\.(edl|xml|fcpxml|aaf|otio)$/i.test(p)) await openEdit(p);
  }
  if (!v) return;
  for (const p of paths) {
    if (/\.(mov|mp4|mxf|m4v|avi|mkv)$/i.test(p)) await setRef(p);
    else if (await call("is_folder", { path: p })) await setMedia(p);
  }
}
if (T) {
  call("first").then(p => p && openEdit(p));
  T.event.listen("progress", e => progress(...e.payload));
  T.webview.getCurrentWebview().onDragDropEvent(e => {
    app.classList.toggle("over", e.payload.type === "enter" || e.payload.type === "over");
    if (e.payload.type === "drop") drop(e.payload.paths);
  });
}
window.VCM?.ready?.({ openEdit, setMedia, setRef, progress });
}

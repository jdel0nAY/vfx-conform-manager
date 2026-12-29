// Saves the cut of a comp as Final Cut XML, for VFX Conform Manager. ES3 only.
// Select one or more comps in the Project panel (or open one), then File > Scripts > Run Script File.
// Nested ? : and mixed && || stay in brackets: ExtendScript does not read them the way JavaScript does.
// It only reads the project: nothing is changed, added or saved in it.
// Without questions: set VCM_EXPORT = { comps: ["name"], out: "D:/folder/edit.xml" } first; VCM_EXPORT.report gets the text.
(function (job) {
    var TICKS = 254016000000; // Premiere's ticks in a second
    var files = {}, comps = {}, notes = [], noted = {}, clips = 0;

    function esc(text) {
        return String(text).replace(/[\x00-\x08\x0b\x0c\x0e-\x1f]/g, "").replace(/[&<>"]|[^\x00-\x7e]/g, function (c) { return "&#" + c.charCodeAt(0) + ";"; })
            // Two halves of one character (emoji) are one number in XML.
            .replace(/&#(5[56]\d{3});&#(5[67]\d{3});/g, function (all, a, b) { return a >= 55296 && a < 56320 && b >= 56320 && b < 57344 ? "&#" + ((a - 55296) * 1024 + (b - 56320) + 65536) + ";" : all; });
    }
    function tag(name, value) { return "<" + name + ">" + esc(value) + "</" + name + ">"; }
    function bool(v) { return v ? "TRUE" : "FALSE"; }
    function note(text) { if (!noted[text]) { noted[text] = 0; notes.push(text); } noted[text]++; }

    function rateOf(fps) {
        var base = Math.max(1, Math.round(fps)), ntsc = (Math.abs(fps * 1.001 - base) < 0.004) && (Math.abs(fps - base) > 0.004);
        return { base: base, ntsc: ntsc, fps: ntsc ? base * 1000 / 1001 : base, whole: ntsc || Math.abs(fps - base) < 0.004, ticks: ntsc ? TICKS * 1001 / (base * 1000) : TICKS / base };
    }
    function rateXml(r) { return "<rate>" + tag("timebase", r.base) + tag("ntsc", bool(r.ntsc)) + "</rate>"; }
    function size(item) { return "<samplecharacteristics>" + tag("width", item.width) + tag("height", item.height) + "</samplecharacteristics>"; }

    function url(path) {
        var parts = path.replace(/\\/g, "/").split("/"), i;
        for (i = 0; i < parts.length; i++) { parts[i] = encodeURIComponent(parts[i]); }
        path = parts.join("/");
        if (path.substr(0, 2) === "//") { return "file:" + path; }
        return "file://localhost" + (path.charAt(0) === "/" ? "" : "/") + path;
    }
    function fileXml(item) {
        var id = "file-" + item.id, main = item.mainSource, r = rateOf(item.frameRate || 24), path = "", x;
        if (files[id]) { return "<file id=\"" + id + "\"/>"; }
        files[id] = true;
        if (main instanceof FileSource) { path = (item.footageMissing && main.missingFootagePath) ? main.missingFootagePath : (main.file ? main.file.fsName : ""); }
        x = "<file id=\"" + id + "\">" + tag("name", path ? path.replace(/^.*[\/\\]/, "") : item.name);
        if (path) { x += tag("pathurl", url(path)); } else { note("placeholder without a file: " + item.name); }
        if (!main.isStill && main.conformFrameRate && Math.abs(main.conformFrameRate - main.nativeFrameRate) > 0.004 && !/\.(exr|dpx|tiff?|png|jpe?g|tga|cin|psd)$/i.test(path)) {
            note("read at " + main.conformFrameRate + " fps instead of the file's own " + main.nativeFrameRate + ", check its frames: " + item.name);
        }
        return x + rateXml(r) + tag("duration", main.isStill ? 1 : Math.max(1, Math.round(item.duration * r.fps))) + "<media><video>" + size(item) + "</video></media></file>";
    }

    // ---- moves ----
    function prop(layer, name) {
        var group = layer.property("ADBE Transform Group");
        return group ? group.property(name) : null;
    }
    function value(p, t, otherwise) {
        var v = p ? p.valueAtTime(t, false) : otherwise;
        return typeof v === "object" ? [v[0], v[1]] : v;
    }
    function apart(layer) { var p = prop(layer, "ADBE Position"); return p && p.dimensionsSeparated; }
    var MOVES = ["ADBE Anchor Point", "ADBE Position", "ADBE Scale", "ADBE Rotate Z"];
    function moving(layer) {
        var names = apart(layer) ? MOVES.concat(["ADBE Position_0", "ADBE Position_1"]) : MOVES, i, p;
        for (i = 0; i < names.length; i++) { p = prop(layer, names[i]); if (p && p.isTimeVarying) { return true; } }
        return layer.parent ? moving(layer.parent) : false;
    }
    // Where the layer sits in the comp, with its parents counted in: anchor, position, scale, rotation.
    function pose(layer, t) {
        var a = value(prop(layer, MOVES[0]), t, [0, 0]), s = value(prop(layer, MOVES[2]), t, [100, 100]), r = value(prop(layer, MOVES[3]), t, 0), p, up, x, y, turn;
        p = apart(layer) ? [value(prop(layer, "ADBE Position_0"), t, 0), value(prop(layer, "ADBE Position_1"), t, 0)] : value(prop(layer, MOVES[1]), t, [0, 0]);
        if (layer.parent) {
            up = pose(layer.parent, t);
            x = (p[0] - up[0]) * up[4] / 100; y = (p[1] - up[1]) * up[5] / 100; turn = up[6] * Math.PI / 180;
            p = [up[2] + x * Math.cos(turn) - y * Math.sin(turn), up[3] + x * Math.sin(turn) + y * Math.cos(turn)];
            s = [s[0] * up[4] / 100, s[1] * up[5] / 100]; r += up[6];
        }
        return [a[0], a[1], p[0], p[1], s[0], s[1], r];
    }
    // The fewest straight lines through every frame's value, so curves and expressions come through too.
    function fewest(list, near) {
        var keep = { 0: true }, stack = [[0, list.length - 1]], out = [], a, b, i, k, d, far, at, pair;
        keep[list.length - 1] = true;
        while (stack.length) {
            pair = stack.pop(); a = pair[0]; b = pair[1]; far = near; at = -1;
            for (i = a + 1; i < b; i++) {
                for (k = 0; k < list[i].length; k++) {
                    d = Math.abs(list[i][k] - (list[a][k] + (list[b][k] - list[a][k]) * (i - a) / (b - a)));
                    if (d > far) { far = d; at = i; }
                }
            }
            if (at > 0) { keep[at] = true; stack.push([a, at], [at, b]); }
        }
        for (i = 0; i < list.length; i++) { if (keep[i]) { out.push(i); } }
        if (out.length === 2) {
            for (d = 0, k = 0; k < list[0].length; k++) { d = Math.max(d, Math.abs(list[0][k] - list[out[1]][k])); }
            if (d <= near) { out = [0]; }
        }
        return out;
    }
    function param(id, label, list, near, when, write) {
        var keys = fewest(list, near), x = "<parameter>" + tag("parameterid", id) + tag("name", label) + "<value>" + write(list[0]) + "</value>", i;
        for (i = 0; keys.length > 1 && i < keys.length; i++) { x += "<keyframe>" + tag("when", when(keys[i])) + "<value>" + write(list[keys[i]]) + "</value></keyframe>"; }
        return x + "</parameter>";
    }
    function filter(name, id, inside) {
        return "<filter><effect>" + tag("name", name) + tag("effectid", id) + tag("effecttype", id === "timeremap" || id === "basic" || id === "opacity" ? "motion" : "filter") + tag("mediatype", "video") + (inside || "") + "</effect></filter>";
    }
    function column(list, from, count) { var out = [], i; for (i = 0; i < list.length; i++) { out.push(list[i].slice(from, from + count)); } return out; }
    function one(v) { return String(v[0]); }

    // ---- clips ----
    function sourceAt(layer, t) {
        return layer.timeRemapEnabled ? layer.property("ADBE Time Remapping").valueAtTime(t, false) : (t - layer.startTime) * 100 / layer.stretch;
    }
    // Which source time the clip starts on and how fast it plays.
    function timing(layer, from, to, r, source) {
        var n = to - from, own = source.rate, at = [], i, first, last, step, off = 0, out = { speed: 1, reverse: false, hold: false, ramp: false };
        for (i = 0; i < n; i++) { at.push(sourceAt(layer, (from + i) / r.fps) * own.fps); }
        first = at[0]; last = at[n - 1];
        step = n > 1 ? (last - first) / (n - 1) * r.fps / own.fps : (layer.timeRemapEnabled ? 0 : 100 / layer.stretch);
        for (i = 1; i < n - 1; i++) { off = Math.max(off, Math.abs(at[i] - (first + (last - first) * i / (n - 1)))); }
        out.ramp = off > 0.05;
        if (Math.abs(step) < 1e-5) { out.hold = !out.ramp; step = 1; }
        if (Math.abs(Math.abs(step) - 1) < 1e-4) { step = step < 0 ? -1 : 1; }
        out.reverse = step < 0; out.speed = Math.abs(step);
        first = out.reverse ? last : first;
        if (Math.abs(first - Math.round(first)) < 0.01) { first = Math.round(first); }
        // Stay clear of the line between two source frames. Stretched backwards, a frame is entered from its end.
        if (out.reverse && !layer.timeRemapEnabled) { first -= 0.03; } else if (out.hold || out.reverse || out.speed !== 1) { first += 0.01; }
        out.first = Math.max(0, first) * own.ticks;
        return out;
    }
    function blend(layer) {
        var known = [["DARKEN", "darken"], ["MULTIPLY", "multiply"], ["LIGHTEN", "lighten"], ["SCREEN", "screen"], ["ADD", "add"], ["OVERLAY", "overlay"], ["SOFT_LIGHT", "softlight"], ["HARD_LIGHT", "hardlight"], ["DIFFERENCE", "difference"], ["SUBTRACT", "subtract"]], i;
        for (i = 0; i < known.length; i++) { if (layer.blendingMode === BlendingMode[known[i][0]]) { return known[i][1]; } }
        return layer.blendingMode === BlendingMode.NORMAL ? "" : "other";
    }
    function effects(layer) {
        var list = [], group = layer.property("ADBE Effect Parade"), i;
        // The color setup of a comp this tool built is made again from the files.
        function ours(e) { return /^vcm/.test(layer.comment) && /^ADBE OCIO (Color Space|Display) Transform$/.test(e.matchName); }
        for (i = 1; group && i <= group.numProperties; i++) { if (group.property(i).enabled && !ours(group.property(i))) { list.push(group.property(i).name); } }
        group = layer.property("ADBE Mask Parade");
        if (group && group.numProperties) { list.push("Mask"); }
        if (layer.hasTrackMatte) { list.push("Track matte"); }
        if (layer.threeDLayer) { list.push("3D layer"); }
        return list;
    }
    function clip(layer, comp, r, from, to, on) {
        var kind = layer.matchName, item = layer.source, main = item instanceof FootageItem ? item.mainSource : null, extra = effects(layer), n = to - from;
        var solid = main && main instanceof SolidSource, title = kind === "ADBE Text Layer" || kind === "ADBE Vector Layer", nested = item instanceof CompItem;
        var t = { speed: 1, first: 0 }, body, mode = blend(layer), poses = [], fades = [], i, c, x, still, moves = "", length = n * r.ticks, stretched = false;
        if (layer.adjustmentLayer) { if (!extra.length) { return ""; } on = false; extra.unshift("Adjustment layer"); }
        if (!title && !item) { return ""; }
        still = solid || title || Boolean(main && main.isStill);
        if (!still) { t = timing(layer, from, to, r, { rate: rateOf(item.frameRate) }); }
        // Final Cut XML counts the frames of a retimed clip, not of its file, and a backwards clip from its end.
        var retimed = !t.ramp && !t.hold && (t.reverse || t.speed !== 1), whole = item && item.duration ? item.duration : n / r.fps, own = item && !still ? rateOf(item.frameRate) : r;
        whole = Math.max(1, Math.round(whole * own.fps)) * own.ticks;
        function count(x) { return !retimed ? x : (t.reverse ? whole - x : x) / t.speed; }
        function when(f) { return Math.round(count(t.first + (t.reverse ? n - f : f) * t.speed * r.ticks) / r.ticks); }
        if (!title && !layer.adjustmentLayer && !(solid && (item.width !== comp.width || item.height !== comp.height))) {
            c = moving(layer) ? n : 1;
            for (i = 0; i < c; i++) { poses.push(pose(layer, (from + i) / r.fps)); if (Math.abs(poses[i][4] - poses[i][5]) > 0.01) { stretched = true; } }
            if (stretched) { extra.push("Scale not the same in width and height"); }
            moves += filter("Basic Motion", "basic",
                param("scale", "Scale", column(poses, 4, 1), 0.05, when, one) + param("rotation", "Rotation", column(poses, 6, 1), 0.02, when, one) +
                param("center", "Center", column(poses, 2, 2), 0.1, when, function (v) { return tag("horiz", v[0] / comp.width - 0.5) + tag("vert", v[1] / comp.height - 0.5); }) +
                param("centerOffset", "Anchor Point", column(poses, 0, 2), 0.1, when, function (v) { return tag("horiz", v[0] / item.width - 0.5) + tag("vert", v[1] / item.height - 0.5); }));
        } else if (solid && !layer.adjustmentLayer) { extra.push("Solid smaller or larger than the comp"); }
        c = prop(layer, "ADBE Opacity");
        if (c && !layer.adjustmentLayer) {
            for (i = 0; i < (c.isTimeVarying ? n : 1); i++) { fades.push([c.valueAtTime((from + i) / r.fps, false)]); }
            if (fades.length > 1 || fades[0][0] !== 100) { moves += filter("Opacity", "opacity", param("opacity", "opacity", fades, 0.2, when, one)); }
        }
        if (mode === "other") { extra.push("Blending mode"); mode = ""; }
        if (t.ramp || t.hold || t.reverse || t.speed !== 1) {
            moves = filter("Time Remap", "timeremap", "<parameter>" + tag("parameterid", "variablespeed") + tag("value", t.ramp ? 1 : 0) + "</parameter><parameter>" + tag("parameterid", "speed") + tag("value", t.hold ? 0 : t.speed * 100) + "</parameter><parameter>" + tag("parameterid", "reverse") + tag("value", bool(t.reverse)) + "</parameter>") + moves;
        }
        if (t.ramp) { note("speed ramp, saved as a constant speed: " + comp.name + ", " + layer.name); }
        for (i = 0; i < extra.length; i++) { moves += filter(extra[i], "ae " + extra[i]); }
        if (!t.hold) { length = Math.round(length * t.speed); }
        c = count(t.first); t.last = count(t.first + length); t.first = Math.min(c, t.last); t.last = Math.max(c, t.last);
        if (title || layer.adjustmentLayer) {
            c = title ? (kind === "ADBE Text Layer" ? "Text" : "Shape") : "Adjustment layer";
            body = "<effect>" + tag("name", c) + tag("effectid", "vcm:" + c) + tag("effecttype", "generator") + tag("mediatype", "video") + "</effect>";
        } else if (solid) {
            c = main.color;
            body = "<effect>" + tag("name", "Color") + tag("effectid", "Color") + tag("effecttype", "generator") + tag("mediatype", "video") + "<parameter>" + tag("parameterid", "fillcolor") + "<value>" + tag("alpha", 255) + tag("red", Math.round(c[0] * 255)) + tag("green", Math.round(c[1] * 255)) + tag("blue", Math.round(c[2] * 255)) + "</value></parameter></effect>";
        } else { body = nested ? sequence(item) : fileXml(item); }
        x = title || solid || layer.adjustmentLayer ? "generatoritem" : "clipitem";
        clips++;
        return "<" + x + " id=\"clip-" + clips + "\">" + tag("name", layer.name) + tag("enabled", bool(on)) + tag("duration", Math.max(1, Math.round(whole / (retimed ? t.speed : 1) / r.ticks))) + rateXml(r) +
            tag("start", from) + tag("end", to) + tag("in", Math.floor(t.first / r.ticks + 0.02)) + tag("out", Math.floor(t.last / r.ticks + 0.02)) + tag("pproTicksIn", Math.round(t.first)) + tag("pproTicksOut", Math.round(t.last)) +
            (mode ? tag("compositemode", mode) : "") + body + moves + "</" + x + ">\n";
    }

    // Layers that overlap in time go on tracks above each other, in the order of the comp.
    function sequence(comp, main) {
        var id = "sequence-" + comp.id, r = rateOf(comp.frameRate), total = Math.round(comp.duration * r.fps), tracks = [], placed = [], solo = false, i, j, layer, from, to, track, c, x;
        if (comps[id] && !main) { return "<sequence id=\"" + id + "\"/>"; }
        comps[id] = true;
        if (!r.whole) {
            if (main) { throw new Error(comp.name + " runs at " + comp.frameRate + " fps, which Final Cut XML cannot say"); }
            note("runs at " + comp.frameRate + " fps, saved as " + r.base + ": " + comp.name);
        }
        for (i = 1; i <= comp.numLayers; i++) { if (comp.layer(i).solo) { solo = true; } }
        for (i = comp.numLayers; i >= 1; i--) {
            layer = comp.layer(i);
            if (!layer.hasVideo || layer.nullLayer || layer.matchName === "ADBE Camera Layer" || layer.matchName === "ADBE Light Layer") { continue; }
            from = Math.round(layer.inPoint * r.fps); to = Math.round(layer.outPoint * r.fps);
            // Backwards, out comes first and is not shown itself (After Effects 26.5). Its own Time-Reverse Layer puts both a hair before the frame.
            if (layer.stretch < 0) { from = Math.floor(layer.outPoint * r.fps + 0.001) + 1; to = Math.ceil(layer.inPoint * r.fps - 0.001); }
            from = Math.max(0, from); to = Math.min(total, to);
            if (to <= from) { continue; }
            c = clip(layer, comp, r, from, to, layer.enabled && !layer.guideLayer && (!solo || layer.solo));
            if (!c) { continue; }
            track = 0;
            for (j = 0; j < placed.length; j++) { if (placed[j][0] < to && from < placed[j][1]) { track = Math.max(track, placed[j][2] + 1); } }
            placed.push([from, to, track]);
            if (!tracks[track]) { tracks[track] = []; }
            tracks[track].push([from, c]);
        }
        x = "<sequence id=\"" + id + "\">" + tag("name", comp.name) + tag("duration", total) + rateXml(r) +
            "<timecode>" + rateXml(r) + tag("frame", Math.round(comp.displayStartTime * r.fps)) + tag("displayformat", "NDF") + "</timecode>" +
            "<media><video><format>" + size(comp) + "</format>\n";
        for (i = 0; i < tracks.length; i++) {
            tracks[i].sort(function (a, b) { return a[0] - b[0]; });
            x += "<track>\n";
            for (j = 0; j < tracks[i].length; j++) { x += tracks[i][j][1]; }
            x += "</track>\n";
        }
        return x + "</video></media></sequence>";
    }

    function chosen() {
        var list = [], items = app.project.items, i, j;
        if (job && job.comps) {
            for (j = 0; j < job.comps.length; j++) {
                for (i = 1; i <= items.length; i++) { if (items[i] instanceof CompItem && items[i].name === job.comps[j]) { list.push(items[i]); break; } }
                if (list.length !== j + 1) { throw new Error("There is no comp named " + job.comps[j]); }
            }
            return list;
        }
        for (i = 0; i < app.project.selection.length; i++) { if (app.project.selection[i] instanceof CompItem) { list.push(app.project.selection[i]); } }
        if (!list.length && app.project.activeItem instanceof CompItem) { list.push(app.project.activeItem); }
        return list;
    }

    var list = chosen(), xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n<xmeml version=\"5\">\n", out, i, text, names = [];
    if (!list.length) { alert("Select the comp that holds the edit in the Project panel, then run this again."); return; }
    out = job && job.out ? new File(job.out) : File.saveDialog("Save the edit of " + list[0].name, "Final Cut XML:*.xml");
    if (!out) { return; }
    if (job && out.exists) { throw new Error("This file is there already: " + out.fsName); }
    for (i = 0; i < list.length; i++) { xml += sequence(list[i], true) + "\n"; names.push(list[i].name); }
    out.encoding = "UTF-8";
    if (!out.open("w")) { throw new Error("Cannot write " + out.fsName + ". Allow scripts to write files in Preferences > Scripting & Expressions."); }
    text = out.write(xml + "</xmeml>\n");
    out.close();
    if (!text) { throw new Error("Could not write all of " + out.fsName); }
    text = "Saved " + names.join(", ") + ": " + clips + " clips.\n" + out.fsName;
    for (i = 0; i < notes.length && i < 15; i++) { text += (i ? "\n" : "\n\nTo check:\n") + notes[i] + (noted[notes[i]] > 1 ? " (" + noted[notes[i]] + "x)" : ""); }
    if (notes.length > 15) { text += "\nand " + (notes.length - 15) + " more"; }
    if (job) { job.report = text; } else { alert(text); }
}(typeof VCM_EXPORT === "undefined" ? null : VCM_EXPORT));

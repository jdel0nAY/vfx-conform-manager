// Every check of VERIFY.md that needs After Effects, in one go. tests/ae_run.sh makes the folder this file has to be in. ES3 only.
// Run it in a new, empty project. It asks nothing, writes everything it sees to ae/results.txt and renders small movies beside it.
(function () {
    var home = (typeof VCM_HOME === "undefined" ? new File($.fileName).parent.fsName : VCM_HOME).replace(/\\/g, "/"), out = home + "/ae", said = [], old = { alert: $.global.alert, confirm: $.global.confirm };
    if (app.project && (app.project.file || app.project.items.length)) { alert("Run this in a new, empty project."); return; }
    if (new Folder(out).exists) { alert("There is an \"ae\" folder already. Rename it first:\n" + out); return; }
    new Folder(out).create();

    // Opened and closed for each line, so that a crash loses nothing.
    function say(t) { var f = new File(out + "/results.txt"); f.encoding = "UTF-8"; f.open("a"); f.writeln(t); f.close(); }
    function check(what, good, seen) { say((good ? "ok    " : "FAIL  ") + what + (good && seen === undefined ? "" : ": " + seen)); }
    $.global.alert = function (t) { said.push(t); say("ALERT " + t); };
    $.global.confirm = function (t) { said.push(t); say("QUESTION " + t); return true; };

    function fresh() { app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); app.newProject(); }
    function all(Kind) { var list = [], i; for (i = 1; i <= app.project.items.length; i++) { if (app.project.items[i] instanceof Kind) { list.push(app.project.items[i]); } } return list; }
    function build(folder) {
        var list = new Folder(home + "/" + folder + "/AfterEffects/v001").getFiles("*_build.jsx");
        if (!list.length) { throw new Error("no script in " + folder); }
        $.evalFile(list[0]);
        return all(CompItem);
    }
    function render(comp, name) {
        var queue = app.project.renderQueue, q, om, k, found = false;
        while (queue.numItems) { queue.item(1).remove(); }
        q = queue.items.add(comp); om = q.outputModule(1);
        for (k = 0; k < om.templates.length && !found; k++) { if (/lossless/i.test(om.templates[k]) && !/alpha|_hidden/i.test(om.templates[k])) { om.applyTemplate(om.templates[k]); found = true; } }
        if (!found) { throw new Error("no Lossless output template"); }
        om.file = new File(out + "/" + name + ".avi");
        queue.render();
        var made = new File(out + "/" + name + ".avi").exists;
        check("rendered " + name, made, made ? undefined : "no file");
    }
    function frames(comp) { return Math.round(comp.duration * comp.frameRate); }
    function save(comp, name) {
        $.global.VCM_EXPORT = { comps: [comp.name], out: out + "/" + name + ".xml" };
        $.evalFile(new File(home + "/export_edit.jsx"));
        say("saved " + name + ".xml: " + String($.global.VCM_EXPORT.report).split("\n")[0]);
        $.global.VCM_EXPORT = null;
    }
    function layers(comp, f) { var i; for (i = 1; i <= comp.numLayers; i++) { f(comp.layer(i)); } }
    function reference(comp) { var r = null; layers(comp, function (l) { if (/^REFERENCE/.test(l.name)) { r = l; } }); return r; }

    var cases = {
        chart: function () { render(build("chart")[0], "chart"); },
        truth: function () {
            var c = build("e2e/ae1"), r = reference(c[0]);
            check("one comp", c.length === 1, c.length);
            check("240 frames from 01:00:00:00", frames(c[0]) === 240 && Math.abs(c[0].displayStartTime - 3600) < 0.001, frames(c[0]) + " from " + c[0].displayStartTime);
            check("six shots, the reference and the view", c[0].numLayers === 8, c[0].numLayers);
            var guide = r && r.locked && r.guideLayer && !r.enabled;
            check("the reference is a locked guide layer, off", guide, guide ? undefined : r ? "it is not" : "none");
            render(c[0], "truth");
            save(c[0], "truth");
            r.locked = false; r.guideLayer = false; r.enabled = true; r.blendingMode = BlendingMode.DIFFERENCE;
            render(c[0], "difference");
        },
        undo: function () {
            var made;
            build("e2e/ae1"); made = app.project.items.length;
            app.executeCommand(16); // Edit > Undo
            say("note  one Undo: " + made + " items before, " + app.project.items.length + " after (0 is right; if not, try Ctrl+Z by hand)");
        },
        two: function () {
            var c = build("e2e/ae4"), seen = {}, twice = 0, list = all(FootageItem), i, path;
            check("two comps, each with its reference", c.length === 2 && reference(c[0]) && reference(c[1]), c.length);
            for (i = 0; i < list.length; i++) { path = list[i].mainSource instanceof FileSource ? list[i].mainSource.file.fsName : ""; if (path && !/_ref\.mp4$/.test(path)) { if (seen[path]) { twice++; } seen[path] = true; } }
            check("footage imported once", twice === 0, twice + " twice");
            for (i = 0; i < c.length; i++) { render(c[i], "two_" + (i + 1)); }
        },
        offline: function () {
            var c = build("offline")[0], before = [], list = all(FootageItem), n = 0, i = 0, moved = 0;
            function times(l) { return [l.name, l.startTime.toFixed(4), l.inPoint.toFixed(4), l.outPoint.toFixed(4)].join(" "); }
            layers(c, function (l) { before.push(times(l)); });
            for (i = 0; i < list.length; i++) {
                if (!list[i].footageMissing && !(list[i].mainSource instanceof PlaceholderSource)) { continue; }
                n++; list[i].replace(new File(home + "/e2e/media/" + list[i].name.replace(/(\.mov)?$/, ".mov")));
            }
            check("three placeholders", n === 3, n);
            i = 0; layers(c, function (l) { if (times(l) !== before[i]) { moved++; say("      was " + before[i] + ", is " + times(l)); } i++; });
            check("Replace Footage keeps the timing", moved === 0, moved + " layers moved");
        },
        foreign: function () {
            var c = build("foreign")[0], marked = 0, bent = 0, keys = 0;
            layers(c, function (l) {
                var p = l.property("ADBE Transform Group").property("ADBE Position"), i, a, b, m, t;
                if (l.property("ADBE Marker").numKeys) { marked++; }
                for (i = 1; i < p.numKeys; i++) {
                    keys++; a = p.keyValue(i); b = p.keyValue(i + 1); t = (p.keyTime(i) + p.keyTime(i + 1)) / 2; m = p.valueAtTime(t, false);
                    if (Math.abs(m[0] - (a[0] + b[0]) / 2) > 0.5 || Math.abs(m[1] - (a[1] + b[1]) / 2) > 0.5) { bent++; say("      halfway " + m.join(", ") + " between " + a.join(", ") + " and " + b.join(", ")); }
                }
            });
            check("both shots carry a marker", marked === 2, marked);
            check("the move is straight between its keys", keys === 2 && bent === 0, keys + " stretches, " + bent + " bent");
        },
        renders: function () { render(build("e2e/swap")[0], "renders"); },
        edit: function () {
            var c, i;
            $.global.VCM_MEDIA = home + "/e2e/media";
            $.evalFile(new File(home + "/ae_edit.jsx"));
            c = all(CompItem);
            for (i = 0; i < c.length; i++) { if (/^Edit/.test(c[i].name)) { save(c[i], "edit"); render(c[i], "edit"); } }
        },
        rebuilt: function () { var c = build("e2e/ae5"), i; for (i = 0; i < c.length; i++) { if (/^Edit/.test(c[i].name)) { render(c[i], "rebuilt"); } } }
    }, name;

    say("After Effects " + app.version);
    for (name in cases) {
        if (!cases.hasOwnProperty(name)) { continue; }
        say("\n== " + name); said = [];
        try { fresh(); cases[name](); } catch (e) { say("STOPPED " + e.toString() + " line " + e.line); }
        check("no alert, no question", said.length === 0, said.length);
    }
    try { fresh(); } catch (e2) { say("STOPPED " + e2.toString()); }
    $.global.alert = old.alert; $.global.confirm = old.confirm;
    say("\nEND");
}());

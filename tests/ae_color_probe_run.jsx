// ES3. Writes everything it finds to a new ae_effects folder in the chart folder. PROBE_ONLY = [4] runs just that config.
(function (data, only) {
    var p = app.project, home, out, log, i, n = 1, first = null, IN = "ADBE OCIO Color Space Transform", VIEW = "ADBE OCIO Display Transform";
    if (p && (p.file || p.numItems)) { alert("Run this in a new, empty project."); return; }
    home = Folder.selectDialog("The chart folder, the one that holds chart.edl");
    if (!home) { return; }
    while ((out = new Folder(home.fsName + "/ae_effects_" + n)).exists) { n++; }
    out.create();
    log = new File(out.fsName + "/probe.txt");
    log.encoding = "UTF-8";
    log.open("w");

    function say(t) { log.writeln(t); }
    function attempt(what, f) {
        var r;
        try { r = f(); say(what + ": " + r); return r; } catch (e) { say(what + ": FAILED " + e.toString()); return null; }
    }
    function fresh() { app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); app.newProject(); return app.project; }
    // A menu's entries come with their family in front: Input/ARRI/ARRI LogC4.
    function choose(fx, number, name, again) {
        var t = fx.property(fx.matchName + "-000" + number), list = t.propertyParameters, k, tail = "/" + name;
        for (k = 0; k < list.length; k++) {
            if (list[k] === name || list[k].slice(-tail.length) === tail) { t.setValue(k + 1); return t.value === k + 1 ? k + 1 : "asked " + (k + 1) + ", is " + t.value; }
        }
        // The menus seem to stay those of the first config of the session: does the effect's own reset renew them?
        if (!again) { fx.property(fx.matchName === IN ? 3 : 5).setValue(1); return "after a reset, " + choose(fx, number, name, true); }
        return "NOT IN THE MENU: " + name + " of " + list.join(" | ");
    }
    function add(layer, what) { return layer.property("ADBE Effect Parade").addProperty(what); }
    function render(comp, name) {
        var q, om, k;
        while (p.renderQueue.numItems) { p.renderQueue.item(1).remove(); }
        q = p.renderQueue.items.add(comp); om = q.outputModule(1);
        for (k = 0; k < om.templates.length; k++) { if (/lossless/i.test(om.templates[k]) && !/alpha|_hidden/i.test(om.templates[k])) { om.applyTemplate(om.templates[k]); break; } }
        om.file = new File(out.fsName + "/" + name + ".avi");
        attempt("render " + name, function () { p.renderQueue.render(); return "done"; });
    }
    function setup(file) {
        p = fresh();
        p.bitsPerChannel = 32; p.colorManagementSystem = 1; p.ocioConfigurationFile = file.fsName;
        say("bits " + p.bitsPerChannel + ", engine " + p.colorManagementSystem + ", config " + p.ocioConfigurationFile + ", working " + p.workingSpace);
    }

    function run(c, n) {
        var file = new File(out.fsName + "/config_" + n + ".ocio"), comp, k, item, layer, view, tries, m;
        say("\n==== CONFIG " + n + ": " + c.name + ", view " + c.view);
        file.encoding = "UTF-8"; file.lineFeed = "Unix"; file.open("w"); file.write(c.text); file.close();
        setup(file);
        comp = p.items.addComp("chart " + n, 640, 360, 1, data.files.length * 8 / 24, 24);
        for (k = 0; k < data.files.length; k++) {
            item = p.importFile(new ImportOptions(new File(home.fsName + "/media/" + data.files[k])));
            layer = comp.layers.add(item);
            layer.startTime = k * 8 / 24; layer.inPoint = k * 8 / 24; layer.outPoint = (k + 1) * 8 / 24;
            if (!c.spaces[data.files[k]]) { say(data.files[k] + ": this config has no space for it"); continue; }
            (function (l, space) {
                attempt(l.name + " from " + space, function () { var fx = add(l, IN); return choose(fx, 1, space) + " to " + choose(fx, 2, "ACEScg"); });
            }(layer, c.spaces[data.files[k]]));
        }
        view = comp.layers.addSolid([1, 1, 1], "View", 640, 360, 1, comp.duration);
        view.adjustmentLayer = true;
        attempt("view", function () {
            var fx = add(view, VIEW), d = c.view.split(" | ");
            say("displays " + fx.property(VIEW + "-0002").propertyParameters.join(" | ") + "; views " + fx.property(VIEW + "-0003").propertyParameters.join(" | "));
            return choose(fx, 1, "ACEScg") + ", " + choose(fx, 2, d[0]) + ", " + choose(fx, 3, d[1]);
        });
        attempt("saved", function () { p.save(new File(out.fsName + "/effects_" + n + ".aep")); return "yes"; });
        if (!first) { first = { file: p.file, n: n }; }
        render(comp, "effects_" + n);
        // Does a working space take under any of the names After Effects itself shows?
        tries = ["ACES/ACEScg", "scene_linear: ACEScg", "scene_linear", "ACEScg ACES Working Space AMPAS S-2014-004"];
        for (m = 0; m < tries.length; m++) {
            (function (name) {
                app.beginSuppressDialogs();
                attempt("working space \"" + name + "\"", function () { p.workingSpace = name; return p.workingSpace; });
                app.endSuppressDialogs(false);
            }(tries[m]));
            if (p.workingSpace && p.workingSpace !== "None") { break; }
        }
        if (p.workingSpace && p.workingSpace !== "None") {
            for (k = 1; k <= comp.numLayers; k++) { comp.layer(k).effectsActive = false; }
            render(comp, "managed_" + n);
            attempt("saved", function () { p.save(new File(out.fsName + "/managed_" + n + ".aep")); return "yes"; });
        }
    }

    for (i = 0; i < data.configs.length; i++) {
        if (only && String(only) !== String(i + 1)) { continue; }
        try { run(data.configs[i], i + 1); } catch (e4) { say("CONFIG " + (i + 1) + ": STOPPED " + e4.toString() + " line " + e4.line); }
    }
    // Do the choices survive closing and opening, after other configs were in use?
    if (first) {
        try {
            say("\n==== OPENED AGAIN: config " + first.n);
            p.close(CloseOptions.DO_NOT_SAVE_CHANGES);
            p = app.open(first.file);
            say("engine " + p.colorManagementSystem + ", config " + p.ocioConfigurationFile);
            for (i = 1; i <= p.numItems; i++) { if (p.item(i) instanceof CompItem) { render(p.item(i), "effects_" + first.n + "_again"); break; } }
        } catch (e5) { say("STOPPED " + e5.toString() + " line " + e5.line); }
    }
    log.close();
    alert("Done: " + log.fsName);
}(PROBE, typeof PROBE_ONLY === "undefined" ? null : PROBE_ONLY));

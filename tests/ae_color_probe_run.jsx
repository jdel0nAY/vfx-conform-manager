// ES3. Writes everything it finds to ae_probe/probe.txt in the chart folder.
(function (data) {
    var p = app.project, home, out, log, i;
    if (p && (p.file || p.numItems)) { alert("Run this in a new, empty project."); return; }
    home = Folder.selectDialog("The chart folder, the one that holds chart.edl");
    if (!home) { return; }
    out = new Folder(home.fsName + "/ae_probe");
    if (out.exists) { alert("ae_probe is already there. Rename it first."); return; }
    out.create();
    log = new File(out.fsName + "/probe.txt");
    log.encoding = "UTF-8";
    log.open("w");

    function say(t) { log.writeln(t); }
    function attempt(what, f) {
        var r;
        try { r = f(); say(what + ": " + r); return r; } catch (e) { say(what + ": FAILED " + e.toString()); return null; }
    }
    // Names a script can see on an object; documented or not.
    function names(o, match) {
        var a = [], k, list, n;
        for (k = 0; k < 2; k++) {
            list = k ? o.reflect.methods : o.reflect.properties;
            for (n = 0; n < list.length; n++) { if (!match || match.test(list[n].name)) { a.push(list[n].name + (k ? "()" : "")); } }
        }
        return a.join(" ");
    }
    var COLOR = /colou?r|ocio|lut|linear|gamma|space|profile|aces|view|display|bits/i;
    function values(o, title) {
        var a = o.reflect.properties, n;
        function one(name) { attempt("  " + title + "." + name, function () { return String(o[name]); }); }
        for (n = 0; n < a.length; n++) { if (COLOR.test(a[n].name)) { one(a[n].name); } }
    }
    function fresh() { app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); app.newProject(); return app.project; }

    say("After Effects " + app.version + " build " + app.buildName + " on " + $.os);
    p = app.project || app.newProject();
    say("PROJECT NAMES " + names(p, COLOR));
    values(p, "project");
    attempt("PROFILES", function () { return p.listColorProfiles().join(" | "); });
    for (i = 0; i < app.effects.length; i++) {
        if (/ocio|opencolor|lut|color space|colour space|profile/i.test(app.effects[i].displayName + " " + app.effects[i].matchName)) { say("EFFECT " + app.effects[i].displayName + " = " + app.effects[i].matchName); }
    }

    function run(c, n) {
        var file = new File(out.fsName + "/config_" + n + ".ocio"), comp, k, item, items = [], layer, q, om, t, pick = null, fx, m;
        say("\n==== CONFIG " + n + ": " + c.name + ", view " + c.view);
        file.encoding = "UTF-8"; file.lineFeed = "Unix"; file.open("w"); file.write(c.text); file.close();
        p = fresh();
        attempt("bits", function () { p.bitsPerChannel = 32; return p.bitsPerChannel; });
        attempt("engine", function () { p.colorManagementSystem = 1; return p.colorManagementSystem; });
        attempt("config", function () { p.ocioConfigurationFile = file.fsName; return p.ocioConfigurationFile; });
        values(p, "project");
        attempt("PROFILES", function () { return p.listColorProfiles().join(" | "); });
        attempt("working", function () { p.workingSpace = "ACEScg"; return p.workingSpace; });
        comp = p.items.addComp("chart " + n, 640, 360, 1, data.files.length * 8 / 24, 24);
        for (k = 0; k < data.files.length; k++) {
            try {
                item = p.importFile(new ImportOptions(new File(home.fsName + "/media/" + data.files[k])));
                items.push(item);
                layer = comp.layers.add(item);
                layer.startTime = k * 8 / 24; layer.inPoint = k * 8 / 24; layer.outPoint = (k + 1) * 8 / 24;
            } catch (e) { say("IMPORT " + data.files[k] + ": FAILED " + e.toString()); }
        }
        if (items.length) {
            if (n === 1) { say("ITEM NAMES " + names(items[0], COLOR)); say("SOURCE NAMES " + names(items[0].mainSource)); say("COMP NAMES " + names(comp, COLOR)); }
            for (k = 0; k < items.length; k++) { say(" " + items[k].name); values(items[k].mainSource, "source"); }
            // What the built-in color effects offer a script.
            for (k = 0; k < app.effects.length; k++) {
                if (!/ocio|opencolor/i.test(app.effects[k].displayName + app.effects[k].matchName)) { continue; }
                try {
                    fx = comp.layer(1).property("ADBE Effect Parade").addProperty(app.effects[k].matchName);
                    for (m = 1; m <= fx.numProperties; m++) {
                        t = fx.property(m);
                        say("  " + app.effects[k].matchName + " / " + t.name + " = " + t.matchName + ", type " + t.propertyValueType + attemptText(t));
                    }
                    fx.remove();
                } catch (e2) { say("EFFECT " + app.effects[k].matchName + ": FAILED " + e2.toString()); }
            }
        }
        attempt("saved", function () { p.save(new File(out.fsName + "/probe_" + n + ".aep")); return "yes"; });
        q = p.renderQueue.items.add(comp); om = q.outputModule(1);
        say("TEMPLATES " + om.templates.join(" | "));
        for (k = 0; k < om.templates.length; k++) { if (/lossless/i.test(om.templates[k]) && !/alpha|_hidden/i.test(om.templates[k])) { pick = om.templates[k]; break; } }
        if (pick) { om.applyTemplate(pick); }
        attempt("OUTPUT", function () { return om.getSettings().toSource(); });
        om.file = new File(out.fsName + "/chart_" + n + ".avi");
        attempt("render", function () { p.renderQueue.render(); return "written to " + om.file.fsName; });
        attempt("picture", function () { comp.saveFrameToPng(4 / 24, new File(out.fsName + "/frame_" + n + ".png")); return "asked"; });
    }
    function attemptText(t) {
        var s = "";
        try { s += ", value " + t.value; } catch (e) { s += ", no value"; }
        try { if (t.isDropdownEffect || t.hasMin) { s += ", from " + t.minValue + " to " + t.maxValue; } } catch (e2) { s += ", no range"; }
        try { s += ", choices " + t.propertyParameters.join(" | "); } catch (e3) { s += ", no choices"; }
        return s;
    }

    for (i = 0; i < data.configs.length; i++) {
        try { run(data.configs[i], i + 1); } catch (e4) { say("CONFIG " + (i + 1) + ": STOPPED " + e4.toString() + " line " + e4.line); }
    }
    // Whether a color setting goes away with one Undo.
    p = fresh();
    attempt("UNDO", function () {
        var before = p.bitsPerChannel + "/" + p.colorManagementSystem, after;
        app.beginUndoGroup("probe"); p.bitsPerChannel = 32; p.colorManagementSystem = 1; p.items.addFolder("x"); app.endUndoGroup();
        app.executeCommand(app.findMenuCommandId("Undo probe") || 16);
        after = p.bitsPerChannel + "/" + p.colorManagementSystem;
        return before + " then " + after + ", items left " + p.numItems;
    });
    log.close();
    alert("Done: " + log.fsName);
}(PROBE));

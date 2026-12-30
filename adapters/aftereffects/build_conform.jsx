// Builds a conform in After Effects from the data block above it. ES3 only.
// It adds one folder to the open project and changes nothing that was there before; before it changes
// the color settings of a project that already has something in it, it asks.
(function (data) {
    if (!app.project) { app.newProject(); }

    var MARK = "vcm";
    var problems = [], switched = "";

    function folder(name, parent) {
        var f = app.project.items.addFolder(name);
        f.comment = MARK;
        if (parent) { f.parentFolder = parent; }
        return f;
    }
    function seconds(frame, comp) { return frame * comp.den / comp.num; }

    function placeholder(m) {
        return app.project.importPlaceholder(m.name, m.width, m.height, m.num / m.den, m.seconds);
    }
    function footage(m) {
        var file, options, item;
        if (m.kind === "solid") { return null; }
        if (m.kind === "file") {
            file = new File(m.path);
            if (!file.exists) {
                problems.push("Not found, placeholder used: " + m.path);
            } else {
                try {
                    options = new ImportOptions(file);
                    if (m.sequence) { options.sequence = true; }
                    if (options.canImportAs && options.canImportAs(ImportAsType.FOOTAGE)) { options.importAs = ImportAsType.FOOTAGE; }
                    item = app.project.importFile(options);
                    if (m.sequence) { item.mainSource.conformFrameRate = m.num / m.den; }
                    return item;
                } catch (e) {
                    problems.push("After Effects could not import, placeholder used: " + m.path + " (" + e.toString() + ")");
                }
            }
        }
        return placeholder(m);
    }

    // ---- color: each file goes into the linear working space, and one layer on top shows the view ----
    var INTO = "ADBE OCIO Color Space Transform", VIEW = "ADBE OCIO Display Transform", oldMenu = false, checked = false;

    function text(path) {
        var f = new File(path), t = null;
        f.encoding = "UTF-8";
        if (f.exists && f.open("r")) { t = f.read(); f.close(); }
        return t;
    }
    // False when the person says no.
    function setColor(c) {
        var p = app.project, mine = text(c.config), same;
        if (mine === null) { alert("The color config is not there any more:\n" + c.config + "\n\nNothing was built."); return false; }
        same = p.colorManagementSystem === 1 && (p.ocioConfigurationFile === c.config || text(p.ocioConfigurationFile) === mine);
        if (p.items.length && !(same && p.bitsPerChannel === 32) && !confirm("This project has other color settings. Switch it to 32 bit and the OpenColorIO config of this conform?\n\nWhat is already in it may look different. Say no to build nothing, then run this in a new project.")) { return false; }
        p.bitsPerChannel = 32;
        if (!same) {
            p.colorManagementSystem = 1;
            p.ocioConfigurationFile = new File(c.config).fsName;
            if (text(p.ocioConfigurationFile) !== mine) { throw new Error("After Effects did not take the color config " + c.config); }
        }
        if (p.workingSpace && p.workingSpace !== "None") {
            problems.push("The project's working space is " + p.workingSpace + ". Set it to None, or colors are converted twice.");
        }
        return true;
    }
    // A menu shows a space with its family in front: Input/ARRI/ARRI LogC4.
    function called(entry, name) { return entry === name || entry.slice(-name.length - 1) === "/" + name; }
    function choose(fx, number, name) {
        var t = fx.property(fx.matchName + "-000" + number), list = t.propertyParameters, k;
        for (k = 0; k < list.length; k++) {
            if (called(list[k], name)) {
                t.setValue(k + 1);
                if (t.value !== k + 1) { break; }
                return;
            }
        }
        throw new Error("After Effects does not offer the color space or view " + name);
    }
    // The menus of a config used earlier in this session would give wrong colors without a word.
    function checkMenu(list) {
        var k, n, found, count = 0, graded = 0, ours = 0;
        for (n = 0; n < data.color.names.length; n++) {
            found = false;
            for (k = 0; k < list.length && !found; k++) { found = called(list[k], data.color.names[n]); }
            if (found) { count++; }
            if (/^Graded /.test(data.color.names[n])) { ours++; }
        }
        // Another config of this tool has the same spaces and more.
        for (k = 0; k < list.length; k++) { if (/^(.*\/)?Graded [^\/]*$/.test(list[k])) { graded++; } }
        if (count < data.color.names.length || graded !== ours) { oldMenu = true; }
    }
    function effect(layer, what, reset) {
        var fx = layer.property("ADBE Effect Parade").addProperty(what);
        // After Effects keeps the menus of the first config of the session until an effect is reset.
        fx.property(reset).setValue(1);
        return fx;
    }
    function convert(layer, space) {
        var fx = effect(layer, INTO, 3);
        if (!checked) { checked = true; checkMenu(fx.property(INTO + "-0001").propertyParameters); }
        choose(fx, 1, space);
        choose(fx, 2, data.color.linear);
    }
    function look(layer) {
        var fx = effect(layer, VIEW, 5);
        choose(fx, 1, data.color.linear);
        choose(fx, 2, data.color.display);
        choose(fx, 3, data.color.view);
    }

    // keys: [[frame, x, y], ...] in comp frames; one key is a plain value.
    function animate(prop, keys, comp, size) {
        var i, v;
        for (i = 0; i < keys.length; i++) {
            v = size === 1 ? keys[i][1] : [keys[i][1], keys[i][2]];
            if (keys.length === 1) { prop.setValue(v); } else { prop.setValueAtTime(seconds(keys[i][0], comp), v); }
        }
        // After Effects may curve new keys by itself; these moves are straight.
        for (i = 1; i <= prop.numKeys; i++) {
            if (prop.isSpatial) {
                prop.setSpatialAutoBezierAtKey(i, false);
                prop.setSpatialContinuousAtKey(i, false);
                prop.setSpatialTangentsAtKey(i, [0, 0, 0], [0, 0, 0]);
            }
            prop.setInterpolationTypeAtKey(i, KeyframeInterpolationType.LINEAR);
        }
    }

    function retime(layer, l, comp) {
        var map, i, j, t, wanted, hold;
        if (!layer.canSetTimeRemapEnabled) { return; }
        layer.startTime = seconds(l.inFrame, comp);
        layer.timeRemapEnabled = true;
        map = layer.property("ADBE Time Remapping");
        for (i = 0; i < l.remap.length; i++) { map.setValueAtTime(seconds(l.remap[i][0], comp), l.remap[i][1]); }
        // Drop the two keys After Effects makes itself.
        for (i = map.numKeys; i >= 1; i--) {
            t = map.keyTime(i);
            wanted = false;
            for (j = 0; j < l.remap.length; j++) {
                if (Math.abs(t - seconds(l.remap[j][0], comp)) < 0.25 * comp.den / comp.num) { wanted = true; }
            }
            if (!wanted && map.numKeys > 1) { map.removeKey(i); }
        }
        hold = l.remap.length === 1;
        for (i = 1; i <= map.numKeys; i++) {
            map.setInterpolationTypeAtKey(i, hold ? KeyframeInterpolationType.HOLD : KeyframeInterpolationType.LINEAR);
        }
    }

    function addLayer(comp, info, l, items) {
        var item = items[l.item], m = data.items[l.item], layer, transform, fit, marker, i, note;
        if (m.kind === "solid") {
            layer = comp.layers.addSolid(m.color, l.name, info.width, info.height, 1, seconds(info.frames, info));
        } else {
            layer = comp.layers.add(item);
        }
        layer.name = l.name;
        layer.comment = l.comment;
        if (m.space) { convert(layer, m.space); }
        if (l.remap) { retime(layer, l, info); } else if (m.kind !== "solid" && !m.still) { layer.startTime = seconds(l.startFrame, info); }
        layer.inPoint = seconds(l.inFrame, info);
        layer.outPoint = seconds(l.outFrame, info);
        transform = layer.property("ADBE Transform Group");
        if (l.anchor) { animate(transform.property("ADBE Anchor Point"), l.anchor, info, 2); }
        if (l.position) { animate(transform.property("ADBE Position"), l.position, info, 2); }
        if (l.scale || l.fit) {
            fit = 1;
            if (l.fit && layer.width && layer.height) { fit = Math.min(info.width / layer.width, info.height / layer.height); }
            note = l.scale || [[0, 100, 100]];
            for (i = 0; i < note.length; i++) { note[i] = [note[i][0], note[i][1] * fit, note[i][2] * fit]; }
            animate(transform.property("ADBE Scale"), note, info, 2);
        }
        if (l.rotation) { animate(transform.property("ADBE Rotate Z"), l.rotation, info, 1); }
        if (l.opacity) { animate(transform.property("ADBE Opacity"), l.opacity, info, 1); }
        if (l.blend) { layer.blendingMode = BlendingMode[l.blend]; }
        for (i = 0; i < l.markers.length; i++) {
            marker = new MarkerValue(l.markers[i]);
            layer.property("ADBE Marker").setValueAtTime(seconds(l.inFrame + i, info), marker);
        }
        if (layer.hasAudio) { layer.audioEnabled = false; }
        if (!l.enabled) { layer.enabled = false; }
        return layer;
    }

    if (data.color && !setColor(data.color)) { return; }
    function viewLayer(comp, info) {
        var l = comp.layers.addSolid([1, 1, 1], "VIEW (off: " + data.color.linear + ")", info.width, info.height, 1, seconds(info.frames, info));
        l.adjustmentLayer = true;
        // Inside another sequence only the outer one's view counts: a guide layer is left out there.
        if (info.inside) { l.guideLayer = true; }
        l.comment = MARK + " view";
        return l;
    }

    app.beginUndoGroup("VFX Conform Manager: " + data.name);
    try {
        // Without a color setup layers mix the way they do in an editing app.
        // "Linearize working color space" keeps linear blending on, so it goes first.
        if (!data.color && (app.project.linearBlending || app.project.linearizeWorkingSpace)) {
            if (!app.project.items.length) {
                try { app.project.linearizeWorkingSpace = false; } catch (e3) {}
                try { app.project.linearBlending = false; } catch (e4) {}
                switched = "This project no longer blends in linear light, so layers mix as in the edit. After Effects starts its next new projects the same way: to get your setting back, turn on \"Linearize working color space\" or \"Blend colors using 1.0 gamma\" in Project Settings, Color, in a new project.";
            }
            if (app.project.linearBlending || app.project.linearizeWorkingSpace) {
                switched = "";
                problems.push("This project blends in linear light (Project Settings, Color: \"Linearize working color space\" or \"Blend colors using 1.0 gamma\"), so dissolves and see-through layers look different from the edit. Switch both off, or keep them if that is what you want.");
            }
        }
        var root = folder(data.name + " (conform)");
        var footageFolder = folder("Footage", root);
        var offlineFolder = null;
        var items = [], comps = [], i, j, m, info, comp, ref, main;

        for (i = 0; i < data.items.length; i++) {
            m = data.items[i];
            if (m.kind === "comp") { items.push(null); continue; }
            items.push(footage(m));
            if (!items[i]) { continue; }
            items[i].comment = m.comment || MARK;
            if (m.kind === "offline") {
                if (!offlineFolder) { offlineFolder = folder("Offline", footageFolder); }
                items[i].parentFolder = offlineFolder;
            } else {
                items[i].parentFolder = footageFolder;
            }
        }
        // Nested sequences come first in the list, so they exist when they are needed.
        for (i = 0; i < data.comps.length; i++) {
            info = data.comps[i];
            comp = app.project.items.addComp(info.name, info.width, info.height, 1, seconds(info.frames, info), info.num / info.den);
            comp.parentFolder = root;
            comp.comment = MARK;
            comp.displayStartTime = seconds(info.startFrame, info);
            for (j = 0; j < info.layers.length; j++) {
                try {
                    addLayer(comp, info, info.layers[j], items);
                } catch (e2) {
                    problems.push(info.name + ", " + info.layers[j].name + ": " + e2.toString());
                }
            }
            if (data.color) {
                look(viewLayer(comp, info));
            }
            comps.push(comp);
            for (j = 0; j < info.items.length; j++) { items[info.items[j]] = comp; }
        }
        main = comps[data.main];
        for (i = 0; i < data.references.length; i++) {
            info = data.comps[data.references[i].comp];
            ref = footage({ kind: "file", path: data.references[i].path, name: "Reference", width: info.width, height: info.height, num: info.num, den: info.den, seconds: seconds(info.frames, info) });
            ref.parentFolder = footageFolder;
            ref.comment = MARK + " reference";
            ref = comps[data.references[i].comp].layers.add(ref);
            ref.name = "REFERENCE (guide, off)";
            ref.startTime = seconds(-data.references[i].offset, info);
            if (data.references[i].space) { convert(ref, data.references[i].space); look(ref); }
            ref.guideLayer = true;
            ref.enabled = false;
            if (ref.hasAudio) { ref.audioEnabled = false; }
            ref.locked = true;
        }
        main.openInViewer();
    } finally {
        app.endUndoGroup();
    }
    if (oldMenu) { problems.unshift("After Effects still lists the color spaces of an earlier config. Colors may be wrong: close After Effects, start it again and build in a new project."); }
    if (problems.length) {
        alert("The conform was built with " + problems.length + " problem(s):\n\n" + problems.slice(0, 15).join("\n") + (problems.length > 15 ? "\n..." : "") + (switched ? "\n\n" + switched : ""));
    } else if (switched) { alert("The conform was built.\n\n" + switched); }
}(VCM_DATA));

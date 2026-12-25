// Builds a conform in After Effects from the data block above it. ES3 only.
// It adds one folder to the open project and changes nothing that was there before.
(function (data) {
    if (!app.project) { app.newProject(); }

    var MARK = "vcm";
    var problems = [];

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
        for (i = 0; i < l.markers.length; i++) {
            marker = new MarkerValue(l.markers[i]);
            layer.property("ADBE Marker").setValueAtTime(seconds(l.inFrame + i, info), marker);
        }
        if (layer.hasAudio) { layer.audioEnabled = false; }
        if (!l.enabled) { layer.enabled = false; }
        return layer;
    }

    app.beginUndoGroup("VFX Conform Manager: " + data.name);
    try {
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
            ref.guideLayer = true;
            ref.enabled = false;
            if (ref.hasAudio) { ref.audioEnabled = false; }
            ref.locked = true;
        }
        main.openInViewer();
    } finally {
        app.endUndoGroup();
    }
    if (problems.length) {
        alert("The conform was built with " + problems.length + " problem(s):\n\n" + problems.slice(0, 15).join("\n") + (problems.length > 15 ? "\n..." : ""));
    }
}(VCM_DATA));

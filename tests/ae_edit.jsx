// An edit made the way people cut in After Effects, from the footage of make_media.py. ES3 only.
// In After Effects it asks for the media folder; tests/ae_export.js runs it in the stand-in.
(function () {
    var folder = typeof VCM_MEDIA === "undefined" ? Folder.selectDialog("The folder made by make_media.py").fsName : VCM_MEDIA;
    var FPS = 24, clips = {}, comp, inner, l, up, fade;
    function add(name) { clips[name] = app.project.importFile(new ImportOptions(new File(folder + "/" + name + "_test.mov"))); }
    // Source frame `src` shows on comp frame `from`; `stretch` as in the timeline.
    function cut(into, item, from, to, src, stretch) {
        var layer = into.layers.add(item);
        // Never compare a missing value: in and out came out swapped in After Effects, which fits `undefined < 0` being true there.
        if (stretch) { layer.stretch = stretch; } else { stretch = 100; }
        layer.startTime = from / FPS - src / FPS * stretch / 100;
        // Backwards, both a hair before the frame, as After Effects' own Time-Reverse Layer leaves them.
        layer.inPoint = (stretch < 0 ? to - 0.008 : from) / FPS;
        layer.outPoint = (stretch < 0 ? from - 0.008 : to) / FPS;
        return layer;
    }
    function remap(layer, keys) {
        var p, i;
        layer.timeRemapEnabled = true;
        p = layer.property("ADBE Time Remapping");
        for (i = 0; i < keys.length; i++) { p.setValueAtTime(keys[i][0] / FPS, keys[i][1] / FPS); }
        for (i = p.numKeys; i >= 1; i--) { if (Math.abs(p.keyTime(i) - keys[0][0] / FPS) > 0.01 && Math.abs(p.keyTime(i) - keys[keys.length - 1][0] / FPS) > 0.01) { p.removeKey(i); } }
    }
    add("A001C001"); add("B002C007"); add("C003C002");

    inner = app.project.items.addComp("VFX_010", 640, 360, 1, 100 / FPS, FPS);
    cut(inner, clips.B002C007, 0, 30, 200);
    cut(inner, clips.A001C001, 30, 100, 150);

    comp = app.project.items.addComp("Edit caf\u00e9 & co", 640, 360, 1, 288 / FPS, FPS);
    comp.displayStartTime = 3600;
    cut(comp, clips.A001C001, 0, 48, 10).name = "SH010";
    cut(comp, clips.C003C002, 48, 96, 20, 50).name = "Twice as fast";
    cut(comp, clips.B002C007, 96, 144, 100, -100).name = "Backwards";
    cut(comp, inner, 144, 192, 5).name = "Pre-comp";
    remap(cut(comp, clips.A001C001, 192, 216, 0), [[192, 77]]);
    remap(cut(comp, clips.C003C002, 216, 240, 0), [[216, 60], [240, 96]]);

    // Half size, carried by a null that slides from the middle to the right.
    up = comp.layers.addNull(288 / FPS);
    up.property("ADBE Transform Group").property("ADBE Anchor Point").setValue([0, 0]);
    up.property("ADBE Transform Group").property("ADBE Scale").setValue([50, 50]);
    up.property("ADBE Transform Group").property("ADBE Position").setValueAtTime(240 / FPS, [320, 180]);
    up.property("ADBE Transform Group").property("ADBE Position").setValueAtTime(264 / FPS, [440, 180]);
    l = cut(comp, clips.B002C007, 240, 288, 30);
    l.name = "Carried";
    l.parent = up;
    l.property("ADBE Transform Group").property("ADBE Position").setValue([0, 0]);
    l.property("ADBE Transform Group").property("ADBE Scale").setValue([100, 100]);

    // A dissolve on its own layer, with a curve.
    l = cut(comp, clips.B002C007, 40, 60, 210);
    l.name = "Dissolve";
    fade = l.property("ADBE Transform Group").property("ADBE Opacity");
    fade.setValueAtTime(40 / FPS, 0);
    fade.setValueAtTime(52 / FPS, 100);
    fade.setInterpolationTypeAtKey(1, KeyframeInterpolationType.BEZIER);
    fade.setInterpolationTypeAtKey(2, KeyframeInterpolationType.BEZIER);

    l = cut(comp, clips.C003C002, 100, 120, 0);
    l.name = "Switched off";
    l.enabled = false;
    l.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2");
    comp.openInViewer();
}());

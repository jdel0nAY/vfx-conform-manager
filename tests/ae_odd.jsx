// Layers that cannot come through whole, for tests/ae_export.js: each has to be named, not dropped.
(function () {
    var FPS = 24000 / 1001, a = app.project.importFile(new ImportOptions(new File(VCM_MEDIA + "/A001C001_test.mov"))), gone, comp, l, map;
    comp = app.project.items.addComp("Odd", 640, 360, 1, 240 / FPS, FPS);
    comp.layers.add(a);
    l = comp.layers.add(a); l.name = "Ramp"; l.outPoint = 100 / FPS; l.timeRemapEnabled = true;
    map = l.property("ADBE Time Remapping"); map.setValueAtTime(50 / FPS, 1); map.setValueAtTime(100 / FPS, 9);
    l = comp.layers.addSolid([1, 0, 0.2], "Red", 640, 360, 1, 1); l.startTime = 1; l.outPoint = 2;
    l = comp.layers.addSolid([1, 1, 1], "Grade", 640, 360, 1, 4); l.adjustmentLayer = true; l.outPoint = 4; l.property("ADBE Effect Parade").addProperty("Curves");
    l = comp.layers.add(a); l.name = "Flipped"; l.outPoint = 1; l.blendingMode = BlendingMode.SCREEN; l.threeDLayer = true;
    l.property("ADBE Transform Group").property("ADBE Scale").setValue([-100, 100]);
    l = comp.layers.add(app.project.importPlaceholder("Lost shot", 640, 360, 24, 5)); l.outPoint = 2;
    comp.openInViewer();
}());

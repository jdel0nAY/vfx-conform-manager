# How to verify

## Without an Adobe app
1. `cargo test`: readers, Prep, linking, After Effects data.
2. `cargo build --release && tests/end_to_end.sh`: 240 made-up frames, each carrying its own number, compared with `tests/truth.json` in both reference movies and in the After Effects script (run in a stand-in, which is not After Effects). It puts made-up renders over three shots (a newer version, a speed change in the render, a backwards shot from a grade) and checks every frame again. It also builds two edits in one script, and checks that the viewer shows the right movie frame 300 times, in order and jumping around.
3. `tests/color.sh NEW_FOLDER`: a colour chart in 18 kinds of file (14 camera and working spaces, HDR, three graded pictures), through ACES 2.0 and ACES 1.0, in the reference movies and the viewer. The right values come from the official OpenColorIO 2.6.0 (`tests/make_color_truth.py`). Pass: within 3 of 255 in the 8-bit pictures (10 next to black, where one step of a 10-bit file is about 5). `cargo test` checks the conversion itself within one 10-bit step, that every space and view in the menus works, that unclear files are asked about, and that a show's own config is read by its own names. In the menus test a right number is not checked for each entry, only that there is one.
4. Optional, local only: `VCM_SOLO=folder cargo test --release --test refcheck -- --ignored --nocapture sol_levante`. The folder holds `anim.mov` (Netflix Open Content, `SolLevante_Animatics_ver1_H264.mov`, CC BY 4.0) and `SolLevante_Animatics_ver1_H264.otio` from github.com/darbyjohnston/otio-oc-examples.
5. The window, on Linux: build `vcm-app` (see the readme), then `xvfb-run -a -s '-screen 0 1400x900x24' dbus-run-session python3 tests/drive_window.py NEW_FOLDER MEDIA_FOLDER`. It opens, links, compares, steps, plays, builds, stops halfway, makes packages of one and of several sequences, replaces shots by name, by version and by hand, and sets color for a folder. It needs `webkit2gtk-driver`. The file dialogs are not covered.

Every push also runs steps 1 to 3 on a Windows machine at GitHub, with the ffmpeg of the day, and builds the window there (`.github/workflows/windows.yml`).

## In the real After Effects, on Windows (not done yet)
Write down the After Effects version first.
1. Make the media: `python tests/make_media.py C:\vcm-test\media`, copy `tests/truth.edl` to `C:\vcm-test`.
2. `vcm prep` then `vcm ae` as in `tests/end_to_end.sh`, with `--ref` set to the clean reference.
3. New empty project in After Effects. File > Scripts > Run Script File, pick `truth_v001_build.jsx`.
4. Expect: no alert; one folder "Truth test (conform)"; one comp, 240 frames, starting at 01:00:00:00; six shots plus a locked, switched-off guide layer. One Undo removes all of it.
5. Render the comp to `ae.mp4` (H.264, 640x360, 24 fps) and run `python tests/check_movie.py ae.mp4`. **Pass: 240 frames, 0 wrong.**
6. Switch the reference layer on, set it to Difference: the picture stays black apart from compression noise.
7. Run an edit offline (no `--media`): placeholders appear, and Replace Footage on one keeps the timing.
8. Run a file full of foreign effects (a Resolve XML with a Crop, a Premiere XML with third-party effects): it opens with no error and the shots carry markers.
9. Run an edit with a clip that has three or more position keys: the motion path is straight between keys (After Effects can curve them by itself; the script switches that off).
10. Build two sequences in one script: two comps in one folder, each with its own reference layer, footage imported once.
11. Put a folder of renders over the edit, one as EXR with handles and a timecode: the comp shows the right frames, and the layer keeps its cut and its move.
12. An After Effects edit and back. In a new project run `tests/ae_edit.jsx` (pick the media folder), then `adapters/aftereffects/export_edit.jsx`. `vcm ae` on that XML gives a second comp: render both comps to movies and compare. Every frame number is the same. Look hardest at "Backwards" (comp frames 96 and 143): which source frame a reversed layer starts on is an assumption until this has been run.
13. After all of that passes: the same on a real edit with its reference movie. Keep its files and pictures out of this repository.
Evidence: the check output, one screenshot of the timeline, the version number.

## Color in a real After Effects

Adobe documents little of this, so a script asked the real application (After Effects 26.5 on Windows). A script can turn on OpenColorIO, choose a config file and set 32 bit. It cannot set the working space to `ACEScg` by that name, and there is no setting for the space of one file. The effects "OCIO Color Space Transform" and "OCIO Display Transform" list every space and view by name but keep a number, and their menus stay those of the first config used since After Effects was started, until the effect's own Reset is pressed.

The chart through those effects, with four small configs: in a fresh session every file the config has a space for was right (160 colours, at most 2 off by 3 or 4 of 255). With a second config in the same session, only the files whose effect had been reset were right. So the build script resets each effect before choosing.

Not done yet: the chart through the build script itself.

1. `sh tests/color.sh NEW_FOLDER` leaves two scripts in `NEW_FOLDER/ae/AfterEffects`: `v001` with the short config, `v002` with the full one. Without a shell: `python tests/color_chart.py make NEW_FOLDER`, then `vcm ae` twice as in that file.
2. Start After Effects, new empty project, run the script of `v001`. Expect no alert and no question. Render the comp lossless as `short.avi`.
3. **Without closing After Effects**, new project, the script of `v002`. Expect no alert. Render `full.avi`. This is the case that went wrong before.
4. In that project run the script of `v001`: it asks about the color settings. Say no: nothing is added.
5. `python tests/color_chart.py check NEW_FOLDER MOVIE "Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video"` for both. **Pass: 160 patches, 0 wrong**; a few off by 3 or 4 in a lossless 8-bit movie are noted, not failed.
6. Save, close, open again, render one frame: the same picture.

`tests/color.sh` runs steps 2 to 4 in the stand-in, which copies the menu behaviour above. `tests/ae_color_probe.py` makes the script that asked After Effects.

## Not covered yet
Real After Effects, the window on Windows (WebView2, dialogs, dropping files, "Show" in Explorer), Windows paths on a real drive, files straight from a camera (their own color notes were made up for the test), MXF/R3D/BRAW media, After Effects' own handling of drop-frame start times.

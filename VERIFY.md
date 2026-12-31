# How to verify

## Without an Adobe app
1. `cargo test`: readers, Prep, linking, After Effects data.
2. `cargo build --release && tests/end_to_end.sh`: 240 made-up frames, each carrying its own number, compared with `tests/truth.json` in both reference movies and in the After Effects script (run in a stand-in, which is not After Effects). It puts made-up renders over three shots (a newer version, a speed change in the render, a backwards shot from a grade) and checks every frame again. It also builds two edits in one script, and checks that the viewer shows the right movie frame 300 times, in order and jumping around. Exported movies are checked the same way: the whole edit and each shot with its handles, frame by frame, in H.264 and ProRes 4444. The XML for Premiere and for Resolve must read back as the same cut list, and with `lua5.1` installed the Resolve script runs against a stand-in that has one clip a frame late.
2b. `cargo build && sh tests/format.sh`: the format file from EGGZ (`eggz-conform.json`). Without it the shot names are as before; a file beside the edit or given with `--format` sets prefix, step, digits, handles, frame rate, size and the OCIO config; an option still wins; a newer or broken file stops the run with a sentence and writes nothing. Pass: "format file: all good".
3. `tests/color.sh NEW_FOLDER`: a colour chart in 18 kinds of file (14 camera and working spaces, HDR, three graded pictures), through ACES 2.0 and ACES 1.0, in the reference movies, the exports in both codecs (whole and shot by shot) and the viewer. The right values come from the official OpenColorIO 2.6.0 (`tests/make_color_truth.py`). Pass: within 3 of 255 in the 8-bit pictures (10 next to black, where one step of a 10-bit file is about 5). `cargo test` checks the conversion itself within one 10-bit step, that every space and view in the menus works, that unclear files are asked about, and that a show's own config is read by its own names. In the menus test a right number is not checked for each entry, only that there is one.
4. Optional, local only: `VCM_SOLO=folder cargo test --release --test refcheck -- --ignored --nocapture sol_levante`. The folder holds `anim.mov` (Netflix Open Content, `SolLevante_Animatics_ver1_H264.mov`, CC BY 4.0) and `SolLevante_Animatics_ver1_H264.otio` from github.com/darbyjohnston/otio-oc-examples.
5. The window, on Linux: build `vcm-app` (see the readme), then `xvfb-run -a -s '-screen 0 1400x900x24' dbus-run-session python3 tests/drive_window.py NEW_FOLDER MEDIA_FOLDER`. It opens, links, compares, steps, plays, builds, stops halfway, makes packages of one and of several sequences, replaces shots by name, by version and by hand, and sets color for a folder. It needs `webkit2gtk-driver`. It also opens an edit with an `eggz-conform.json` beside it (shot name and handles follow it, a newer file stops the open). The file dialogs are not covered.

Every push also runs steps 1 to 3 on a Windows machine at GitHub, with the ffmpeg of the day, and builds the window there (`.github/workflows/windows.yml`).

## In the real After Effects, on Windows

Everything that can be asked without a person runs in one go. Two machines are fine, if both see the folder under the same name.
1. `sh tests/ae_run.sh make FOLDER` makes footage, edits and scripts. With a finished `vcm.exe` instead of the sources: `VCM=path/to/vcm.exe VCM_KIT=1 PY=python sh tests/ae_run.sh make FOLDER`. It needs ffmpeg, Python 3 and node.
2. After Effects, new empty project, File > Scripts > Run Script File, `FOLDER/ae_run.jsx`. It asks nothing, takes a few minutes and writes `ae/results.txt` line by line. Expect `END` as the last line and no FAIL, STOPPED, ALERT or QUESTION.
3. `sh tests/ae_run.sh check FOLDER` measures the movies. **Pass: "After Effects: all good".**

What it covers: 240 frames, 0 wrong, from an EDL, from two edits in one script and with new shots over the plates; the reference as a locked guide layer, and its difference with the comp black; Replace Footage on an offline edit; foreign effects as markers; a move straight between its keys; the colour chart through ACES 2.0; an edit made in After Effects (`tests/ae_edit.jsx`) saved, read back and built again, with the same picture on every frame ("Backwards", comp frames 96 to 143, is the one to look at). The line about Undo is only written down.

`node tests/ae_run.js FOLDER` rehearses step 2 in the stand-in.

**Run on 26 December 2026, After Effects 26.5.4.** No error, alert or question. Measured afterwards:
- Every movie right on every frame: 240 of 240 from an EDL, from two edits in one script and with new shots; black against the reference (1 of 255 at most); what After Effects saved, read back (240 of 240).
- An edit made in After Effects, saved, read by vcm and built again: 288 of 288 frames, 1 of 255 at most outside the dissolve.
- Color: 159 of 160 patches. The one off is in a Rec.2020 PQ file whose frames do not name their YUV matrix, only the container does. After Effects then goes by size: BT.601 for SD, BT.709 for HD (computed that way, its numbers come out to within 2 of 255). The chart now has that file labelled in its frames. Run again on 27 December 2026: 160 of 160, 3.6 of 255 at most, and every other check passed again.

Backwards layers, measured the same day: After Effects' own Time-Reverse Layer puts in and out 0.008 frames early (in 39.992, out 7.992) and shows frames 8 to 39; the same layer set by a script to exactly 40 and 8 shows 9 to 39. The export follows both. In the first case After Effects itself rendered one frame in the middle (16) black.

By eye, once: one Undo removes a build, the comp looks right in the timeline, and an edit from Resolve and one from Premiere open without an error. After all of that: a real edit with its reference movie. Keep its files and pictures out of this repository. Write down the After Effects version.

## Color in a real After Effects

Adobe documents little of this, so a script asked the real application (After Effects 26.5 on Windows). A script can turn on OpenColorIO, choose a config file and set 32 bit. It cannot set the working space to `ACEScg` by that name, and there is no setting for the space of one file. The effects "OCIO Color Space Transform" and "OCIO Display Transform" list every space and view by name but keep a number, and their menus stay those of the first config used since After Effects was started, until the effect's own Reset is pressed.

The chart through those effects, with four small configs: in a fresh session every file the config has a space for was right (160 colours, at most 2 off by 3 or 4 of 255). With a second config in the same session, only the files whose effect had been reset were right. So the build script resets each effect before choosing.

**The chart through the build script itself: passed** (After Effects 26.5.4, 25 December 2026, ACES 1.0 view). Short config, then the full one in the same session, then the first project opened again: 158, 158 and 157 of 160 colours within 3 of 255, the others 3.5 at most, from rounding to an 8-bit movie. No alert, and a "no" to its question adds nothing. To repeat it:

1. `sh tests/color.sh NEW_FOLDER` leaves two scripts in `NEW_FOLDER/ae/AfterEffects`: `v001` with the short config, `v002` with the full one. Without a shell: `python tests/color_chart.py make NEW_FOLDER`, then `vcm ae` twice as in that file.
2. Start After Effects, new empty project, run the script of `v001`. Expect no alert and no question. Render the comp lossless as `short.avi`.
3. **Without closing After Effects**, new project, the script of `v002`. Expect no alert. Render `full.avi`. This is the case that went wrong before.
4. In that project run the script of `v001`: it asks about the color settings. Say no: nothing is added.
5. `python tests/color_chart.py check NEW_FOLDER MOVIE "Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video"` for both. **Pass: 160 patches, 0 wrong**; add 4.5 at the end for a lossless 8-bit movie.
6. Save, close, open again, render one frame: the same picture.

`tests/color.sh` runs steps 2 to 4 in the stand-in, which copies the menu behaviour above. `tests/ae_color_probe.py` makes the script that asked After Effects.

## Round Premiere, Resolve and After Effects

`sh tests/apps_run.sh make FOLDER` makes one edit with a dissolve, speed changes, a backwards clip, a freeze, a nest, a clip that is off, moves (one on a retimed clip), opacity and eight blending modes, and `FOLDER/TODO.txt`, which says what to do in each app. Each app starts from what the one before saved. After each, `sh tests/apps_run.sh premiere|resolve|ae FOLDER` compares the cut list with the first one and every frame with the movie vcm wrote. **Pass: "all good" three times**, or every difference was named in the check for that app beforehand.

**First run, 27 December 2026, Premiere 26.0.0, Resolve 19.1.3.7, After Effects 26.5: failed, and useful.** Our own round trip could not see these, because the reader and the writer had the same mistake:
- Final Cut XML counts the frames of a retimed clip, not of its file, and a backwards clip from its end. We counted source frames, so those shots played the wrong part. Fixed both ways, with the numbers of that run as a test (`core/src/retime.rs`).
- Resolve listed a dissolve between clips that meet at the cut and did not mix it. The edges are now written the way Premiere and Resolve write them, under the dissolve. It was not enough, see the second run.
- Premiere drops the blending mode "overlay" on import. The check for Premiere says so now, and the edit above no longer has one.
- Resolve opens a nest into its clips. The comparison and the import script accept that.
- Premiere and After Effects mixed see-through layers in linear light. In Premiere that is a sequence setting, named in the check; an empty After Effects project is now set to mix like an editing app when the view is off. It was not enough, see the second run.

The exported ProRes 4444 file opened and played in Premiere and in Resolve.

**Second run, 29 December 2026, same versions: failed, with less wrong.** Speed changes, backwards clips and the opened nest are right in all three. Wrong pictures of 448: Premiere 31, Resolve 74, After Effects 101.
- Resolve still did not mix the dissolves. It held the first clip until their end. Our file did not say how far a dissolve goes; both Premiere and Resolve then noted it as 0 to 0 in their own exports. It says 0 to 1 now. Confirmed in the third run.
- Premiere imports a freeze (speed 0%) as 100%. For Premiere it is now a clip so slow that it stays on its frame. Confirmed in the third run.
- Premiere drops "subtract" too. The check says so, and the edit no longer has it.
- In Premiere, see-through layers match once "Composite in Linear Color" is off. It is on after an import.
- After Effects had "Linearize working color space" on, which keeps linear blending on. The script now switches both off in an empty project and says so when it cannot. Confirmed in the third run.
- Between two source frames of the 50% clip Resolve shows the next one, Premiere and After Effects the one before. The check for Resolve says so, and the picture comparison allows it there; under the second dissolve those six frames are left out.
- Premiere's XML of that clip read back 3 source frames early: under a dissolve it writes as many extra source frames as the dissolve has, whatever the speed. The reader knows that now, with Premiere's own lines as a test.

`probe.xml` holds the dissolve and the freeze written several ways. `tests/apps_run.sh probe FOLDER` says which ones the apps took.

**Third run, 30 December 2026, same versions: one fault left.** Wrong pictures of 448: Premiere 0, Resolve 24, After Effects 23.
- Right now: both dissolves in Resolve, the freeze in Premiere, mixing in After Effects, and the whole picture in Premiere.
- The freeze moved in Resolve, and After Effects was built from what Resolve saved. We still wrote it as 0% there. The probe shows that 1% holds in both applications and 0% in neither, so both get 1% now. Confirmed in the fourth run.
- The 24th in Resolve is the last frame, which shows the next source frame as said above; the comparison had nothing to hold it against and now leaves it out.
- Premiere's XML of the freeze was read as a clip at 1%. It is read as a freeze now.
- After Effects starts new projects with the settings of the last one, so the script also changed those. It says so now.

**Fourth run, 30 December 2026, commit 06a6c89, same versions: passed in all three.** The same cut list from Premiere (project and XML), Resolve and After Effects, and 0 wrong pictures of 448 in each. The worst 16th of a picture differs by 6 of 255 in Premiere, 11 in Resolve (the limit is 12) and 3 in After Effects. The freeze holds source frame 33 in all three. Premiere's files are those of the third run, compared again; what is written for it had not changed.
For Resolve, seven pictures are not compared: six under the dissolve into the half speed clip, and the last one. In the rest of that clip the next source frame also counts as right. "Overlay" and "subtract" are not in the edit, because Premiere does not import them. It is one made-up edit at 24 fps, not a real job.

## Not covered yet
In Premiere, Resolve and After Effects the handoffs have only been run with the one edit above. Outside them, every sequence of 129 Premiere projects and 18 After Effects projects was written as XML and read back (27 December 2026): of 579 sequences and comps, 13 held only titles, and in the rest, titles aside, the only differences were width and height scaled apart, keys between two frames and blending modes the format does not have.

The window on Windows was tried by hand on 26 December 2026 (dialogs, dropping, playing, color, both builds, "Show"); its layout has changed since. Not tried: files straight from a camera (their own color notes were made up for the test), MXF/R3D/BRAW media, After Effects' own handling of drop-frame start times.

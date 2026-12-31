# VFX Conform Manager

Any edit in, checked and relinked, then built in After Effects, handed to Premiere or Resolve, or written out as a clean conform package or as movies.

![The wide window: a split of edit and reference over a timeline with thumbnails](docs/timeline.png)

**Where it stands, December 2026**
- **Works:** EDL, XML, AAF, OTIO, Premiere and After Effects projects in; checks, relinking, the cut check against the editor's movie, new shots over the footage, color; After Effects, Premiere, Resolve a clean conform package or movies out, and a comparison of what comes back.
- **Tested in the real After Effects 26.5:** every frame right in every test edit, and 159 of 160 test colors ([how, and what the last one is](VERIFY.md)).
- **Tested in the real Premiere 26.0, Resolve 19.1 and After Effects 26.5, one after the other:** the same cut list and 448 of 448 frames right in each, with one made-up edit ([what is in it, and what was left out](VERIFY.md)).
- **Not yet:** a real job, updating the other apps when one saves, EXR pulls.
- **Download for Windows:** [version 0.2.1](https://github.com/jdel0nAY/vfx-conform-manager/releases). If you have an older one, replace it: 0.2.0 shows layered EXR files as offline and can be one frame early on image sequences in the viewer and in movies, and 0.1.0 shows the wrong part of a sped-up, slowed or backwards shot that comes from an XML.

Drop an edit on the window, then a footage folder and the editor's reference movie if you have them. If the edit does not say its size or frame rate, set them at the top. **Timeline** switches between the wide window and a small panel. The wide one has a picture viewer (edit, reference, split or difference), thumbnails on every clip and the movie's own cuts underneath. Space plays, arrows step a frame or jump to the next cut.

![The window with an edit open, its checks listed under a small timeline](docs/window.png)

A file with several sequences, or several files dropped together (one list per reel), shows a list to tick. Everything ticked is checked, built in one After Effects script, or prepped into one version with a folder each. Several reference movies dropped together go to the sequences they are named after.

![Remap: shots of the edit on the left, new files on the right, split against the original](docs/remap.png)

**New shots** puts VFX renders, comps or graded shots over the footage and keeps the cut:

- Drop their folder once the footage is in. Files are found by shot name (`SH010` is `job_SH_010_comp_v003.exr`), then by the name of the original (`A001C003_graded.mov`). The newest version is used, and a later folder goes over an earlier one.
- The right frames come from the timecode, the length of the whole original, or the length of the shot. If only equal handles explain the length, the shot is marked to check.
- **Remap** lists the shots of the edit on one side and the new files on the other. Pick as many files as shots and press Replace, change a version, or go back to the original. Several files that fit one shot are shown, never guessed. Footage with the same name in several folders is linked when one of them sits where the edit says. A numbered sequence may have pictures missing: they come as black, and the check names the ones a shot uses. EXR files with several parts or named layers, as Blender writes them, show the finished comp or the beauty, and the check says which.
- **Original** in the viewer shows the old picture; Split and Difference compare with it.

**Color** says what space every file is in, and shows the edit and writes the reference movies through one view:

![Color: files with their spaces on the left, the picture through the view on the right](docs/color.png)

- The space comes from the camera's notes in the file, its tags, the colours an EXR names, or a name like `A001_LogC4.mov`. Each file shows which. When nothing says, only half is said, or two things disagree, it is marked unknown and shown as it is until you set it, for one file or a whole folder. Only a camera's own note wins over a Rec.709 tag, because cameras put that tag on log too.
- ACES 2.0 and ACES 1.x are built in. Every display and view is there as something to look through, and as an inverse for pictures that are already graded for it (`Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video`). The menus show the usual ones; tick **Show all** for the rest.
- A show's own OpenColorIO config (`.ocio`, `.ocioz`) can be used instead.
- A graded Rec.709 or sRGB file stays exactly as it is. Source files are never changed.
- **After Effects** is set up the same way, with the original files: 32 bit, OpenColorIO, one effect per clip into ACEScg, and the view on a layer on top. Switch that layer off to render ACEScg. The config goes next to the script and has the short list; with **Show all** ticked it has everything. A clip in a space outside the short list is named, and nothing is built until you tick it.

Problems show on the small timeline and in the list under it; click one to see the shot and what will be done about it. Pick what to make at the bottom, an app, the prep package or movies: each has its own risks, so the list follows it. Then build. Every push is built and tested on Windows.

The same engine runs from the command line:

```
vcm list  cut.xml
vcm check cut.edl --ref cut_ref.mov
vcm ae    cut.xml --media D:\job\footage --ref cut_ref.mov
vcm check cut.xml --for resolve
vcm premiere cut.prproj --media D:\job\footage
vcm resolve  cut.prproj --media D:\job\footage
vcm compare  cut.prproj back_from_resolve.xml
vcm prep  cut.xml --media D:\job\footage
vcm prep  cut.xml --media D:\job\footage --color "D:\job\footage\b_cam=ARRI LogC4"
vcm colors LogC
vcm ae    cut.xml --media D:\job\footage --show-all
vcm ae    cut.xml --media D:\job\footage --shots D:\job\comps --shots D:\job\grade
vcm export cut.xml --media D:\job\footage --codec h264,prores --handles 12
vcm prep  R1.edl R2.edl R3.edl --media D:\job\footage --ref R1.mov --ref R2.mov --ref R3.mov
```

Reads CMX 3600 EDL, Final Cut Pro 7 / Premiere / Resolve XML, FCPXML, AAF, OpenTimelineIO, and Premiere (`.prproj`) and After Effects (`.aep`, `.aepx`) projects. Needs `ffmpeg` and `ffprobe` (tested with 6.1 and 9.1) next to the program or on the PATH, or a folder in `VCM_FFMPEG_DIR`.

**A format file from EGGZ.** `--format eggz-conform.json` (or a file of that name next to the first edit) sets the production's shot prefix, number step and digits, handles, frame rate, picture size and the show's OCIO config. Any option you give still wins. `check` and `prep` say when a sequence has another frame rate or size than the file expects. A file from a newer schema is refused. The file is optional; without it nothing changes. Not used yet: keeping the shot names an edit already has (prep always names its shots).

**prep** writes `EDITNAME_conform/Prep/v001/`: one EDL per track, one XML, a shot list with handles, a clean reference movie and one with the data in bars added above and below the picture.

**ae** writes a script to run in After Effects. It adds one folder to the open project, in one undo step. If the project already holds something and has other color settings, it asks first.

**export** writes movies in H.264, ProRes 4444 or both, through the view you look at. The *string-out* is the edit in one piece, with layers, moves, dissolves, nests and blending modes, and the sound of the reference movie if there is one. The *shots* are one movie each, straight from the footage: its own size, frame rate and timecode, no speed change or move, with handles as far as the file goes. `export.txt` says which frames are in each. Every movie is counted after it is written. For untouched camera log in ProRes, set the view to off.

**premiere** writes an XML to import. **resolve** writes the XML and a Lua script for Resolve's console, free or Studio: it sets the frame rate of an empty project, imports, and names every clip that did not land where it should. Nested sequences, colors, clips and tracks that are off, dissolves, constant speeds, moves and the common blending modes go along; what the format has no place for is in the check file.

**compare** puts two cut lists side by side, for instance the edit you sent and the one that came back: what plays when, from which source frame, how fast, where the picture sits and what is in front. It prints every difference.

## An edit that only exists in After Effects
Open the `.aep` itself: each comp that is not inside another one is listed as a sequence. Cuts, layer order, stretch, freezes, reverse, moves with their parents, opacity, pre-comps and file paths come through.

Expressions cannot be worked out from the file: the value written under them is used, and the shot says so. When a move matters and is driven by expressions, select the comp in the Project panel, then File > Scripts > Run Script File, and pick `adapters/aftereffects/export_edit.jsx`. It reads the values from After Effects itself and saves the cut as Final Cut XML, which opens here. The project is only read, not changed.

## Build
```
cargo build --release                                              the command line, vcm
cargo build --release -p vcm-app --features custom-protocol        the window, vcm-app
```
The window uses [Tauri](https://tauri.app) 2: WebView2 on Windows (part of Windows 11), `libwebkit2gtk-4.1-dev` on Linux.

## Limits today
- At half speed and the like, Resolve shows the next source frame where Premiere and After Effects show the one before.
- For Premiere and Resolve the XML has one scale for width and height, whole-frame keys with straight lines between them, ten blending modes (Premiere drops "overlay" and "subtract") and no effects, titles, ramps or sound.
- Movies hold no effects or titles. They are Rec.709 or sRGB: with an HDR or cinema view they are made through ACES SDR, like the reference movies. ProRes is written by ffmpeg, not by an Apple-licensed encoder.
- AAF: speed changes and effects cannot be read. The check says so for the whole file, not per shot.
- Final Cut XML speed ramps come through as a constant speed and are flagged on the shot.
- The movie check looks for a cut wherever the topmost solid picture changes. Layers with a blending mode, transparency, a matte or a key are taken as see-through, going by their settings and effect names; an offline clip is taken as solid.
- A reference built from footage has no sound, repositions or effects. Give the editor's movie to keep them.
- The viewer shows layers, moves, dissolves, nests and ten blending modes, but not effects, and it has no sound.
- New shots are found for a list with its own shot names, or by the original's file name. A folder name alone (`SH010/comp.0001.exr`) is not used; map those by hand.
- The color setup in After Effects needs a version with OpenColorIO 2.5 (tested: 26.5). Its layers mix in linear light, so dissolves and soft edges look a little different from the viewer and the editor's movie. With `--view off` the script turns linear blending off in an empty project, and After Effects then starts new projects that way too; the script says so and how to undo it.
- Do not switch an open After Effects project to another config by hand: its effects remember a number in a menu, not a name.
- When the frames of a movie do not name their YUV matrix (only the container does), After Effects guesses from the size: BT.601 for SD, BT.709 for HD. A Rec.2020 file like that comes out slightly off there, and nowhere else.
- A show's config packed as `.ocioz` has to be unpacked before building for After Effects.
- Reference movies are 8-bit Rec.709 or sRGB. With an HDR or cinema view they are made through ACES SDR for Rec.1886, and the report says so. A config with only HDR or cinema views gets a warning in the report instead.
- Converting is exact, not a lookup table, so it is slow: HD log footage through ACES 2.0 took about 0.3 seconds a frame on 4 cores, against 0.03 for Rec.709.
- A log clip that carries only a Rec.709 tag, with no camera note and nothing in its name, cannot be told from a graded one. The panel then says "Rec.709 tag in the file": look at the picture.
- An HDR tag does not say how bright the grade was; it is taken as 1000 nits.
- LogC3 is taken as EI 800. CDL and LUT files are not read. Camera raw (R3D, ARRIRAW, BRAW) cannot be opened.
- Dissolves and opacity are mixed after the view, as an editor on a Rec.709 timeline sees them.
- From a Premiere or After Effects project, speed ramps come through as a constant speed; text, graphics, effects, masks, mattes and 3D are named on the shot and left out; sound is not carried. Adjustment layers are listed switched off.
- An After Effects project only keeps whole frame rates for its files: 24 in a 23.976 comp is taken as 23.976, until the file itself is linked.

`core/` has the logic, `adapters/` the scripts that run inside other apps, `cli/` the command, `app/` the window. Built on [craft-libs](https://github.com/storytold/craft-libs) (MIT or Apache 2.0), pinned to one commit, and [ocio](https://crates.io/crates/ocio) (BSD-3-Clause), a Rust port of OpenColorIO with its ACES configs. Sample edits in `core/tests/fixtures/otio` come from the OpenTimelineIO project (Apache 2.0). See `VERIFY.md` and `docs/`.

## Licence
[MIT](LICENSE). The sample edits in `core/tests/fixtures/otio` keep their own Apache 2.0 licence, the Premiere and After Effects projects beside them their MIT licence.

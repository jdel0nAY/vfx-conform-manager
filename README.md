# VFX Conform Manager

Any edit in, checked and relinked, then built in After Effects or written out as a clean conform package. This is the engine and its command line; the window comes next.

```
vcm list  cut.xml
vcm check cut.edl --ref cut_ref.mov
vcm ae    cut.xml --media D:\job\footage --ref cut_ref.mov
vcm prep  cut.xml --media D:\job\footage
```

Reads CMX 3600 EDL, Final Cut Pro 7 / Premiere / Resolve XML, FCPXML, AAF and OpenTimelineIO. Needs `ffmpeg` and `ffprobe` on the PATH, or `VCM_FFMPEG_DIR`.

**prep** writes `EDITNAME_conform/Prep/v001/`: one EDL per track, one XML, a shot list with handles, a clean reference movie and one with the data in bars added above and below the picture.

**ae** writes a script to run in After Effects. It adds one folder to the open project, in one undo step.

## Limits today
- AAF: speed changes and effects cannot be read. The check says so for the whole file, not per shot.
- Final Cut XML speed ramps come through as a constant speed and are flagged on the shot.
- A reference built from footage has no sound, repositions or effects. Give the editor's movie to keep them.
- Source files stay as they are; colour is not converted. Log footage looks like log.
- `.prproj` and `.aep` files are not read yet.

`core/` has the logic, `adapters/` the scripts that run inside other apps, `cli/` the command. Built on [craft-libs](https://github.com/storytold/craft-libs) (MIT or Apache 2.0), pinned to one commit. Sample edits in `core/tests/fixtures/otio` come from the OpenTimelineIO project (Apache 2.0). See `VERIFY.md` and `docs/`.

## Licence
[MIT](LICENSE). The sample edits in `core/tests/fixtures/otio` keep their own Apache 2.0 licence.

# Design notes

- **The cut comes back, nothing else.** When a change returns from an app, only timing, order and new shots are taken. Effects and comp work are never changed, and changes are shown before they are applied.
- **No automatic winner.** If two apps changed the same edit, both versions are shown and the user picks.
- **Prep mode:** any edit in, a clean conform package and reference movies out.
- **Burn-ins sit in bars** added above and below. Nothing is drawn on the picture. One fixed template for now.
- **Exact frames.** Timecodes, cuts and frames are whole numbers. Speed changes, reverse and freeze all use time remap keys in After Effects.
- **Nothing is guessed silently.** An unknown frame rate, two possible files or a speed ramp the format lost are all flagged. A wrong frame that looks right is the worst result.
- **craft-libs is pinned** to one commit, because it changes often.
- **Test material** is made up, or public with a clear licence. Never commit footage, edits or paths from a real job.

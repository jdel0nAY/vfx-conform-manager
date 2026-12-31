//! After Effects projects (`.aep`, `.aepx`). craft-aep reads the file; here its comps become
//! sequences the way `adapters/aftereffects/export_edit.jsx` does it inside After Effects: moves are
//! read at every frame with the parents counted in, then kept as the fewest straight lines.
//!
//! A layer has its own clock, `(comp time - start) / stretch`. Keys sit on it, and without a time
//! remap it is the time in the source.
use crate::Result;
use crate::model::*;
use crate::read::blank_clip;
use craft_aep::{BlendMode, Footage, Interpolation, Item, Keyframe, Layer, LayerHeader, LayerType, Project, PropGroup, PropNode, Property};
use craft_timeline::{FrameRate, Tick};
use std::collections::{HashMap, HashSet};

pub(crate) fn read(bytes: &[u8]) -> Result<Edit> {
    let file = craft_aep::parse_any(bytes).map_err(|e| format!("cannot read this After Effects project: {e}"))?;
    let project = Project::new(&file).ok_or("this After Effects project has no project panel")?;
    let mut edit = Edit { format: "After Effects project".into(), ..Default::default() };
    let items: HashMap<u32, Item> = project.all_items().into_iter().filter_map(|i| Some((i.id()?, i))).collect();
    let mut comps: Vec<Comp> = project.all_items().iter().filter_map(Comp::new).collect();

    // The comps a user picks come first, the ones only used inside another after them.
    let used: HashSet<u32> = comps.iter().flat_map(|c| c.layers.iter().filter_map(|l| l.head.source_id)).collect();
    comps.retain(|c| used.contains(&c.id) || c.layers.iter().any(|l| l.shown(&items)));
    comps.sort_by_key(|c| used.contains(&c.id));
    let index: HashMap<u32, usize> = comps.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
    let mut known = HashMap::new();
    for comp in &comps {
        let solo = comp.layers.iter().any(|l| l.head.is_solo());
        let mut placed: Vec<(usize, Clip)> = Vec::new();
        for layer in comp.layers.iter().rev().filter(|l| l.shown(&items)) {
            let Some((from, to)) = layer.range(comp, &items) else { continue };
            let head = &layer.head;
            let on = head.is_video_enabled() && !head.is_guide() && (!solo || head.is_solo());
            let Some(c) = clip(comp, layer, &comps, (from, to, on), &items, &index, &mut known, &mut edit) else { continue };
            // Layers that overlap in time go on tracks above each other, in the order of the comp.
            let track = placed.iter().filter(|(_, p)| p.rec_in < to && from < p.rec_out).map(|(t, _)| t + 1).max().unwrap_or(0);
            placed.push((track, c));
        }
        let mut tracks = vec![Track { enabled: true, clips: vec![] }; placed.iter().map(|p| p.0 + 1).max().unwrap_or(0)];
        placed.into_iter().for_each(|(t, c)| tracks[t].clips.push(c));
        tracks.iter_mut().for_each(|t| t.clips.sort_by_key(|c| c.rec_in));
        edit.sequences.push(Sequence {
            name: comp.name.clone(),
            rate: comp.rate,
            width: comp.size.0,
            height: comp.size.1,
            start_tc: (comp.display_start * comp.fps).round() as i64,
            drop: false,
            tracks,
            audio_clips: comp.layers.iter().filter(|l| l.head.is_audio_enabled() && l.footage(&items).is_some_and(|f| f.audio_sample_rate.is_some())).count(),
            nested: used.contains(&comp.id),
        });
    }
    if edit.sequences.is_empty() {
        return Err("this After Effects project has no comp with a picture in it".into());
    }
    Ok(edit)
}

struct Comp<'f, 'a> {
    id: u32,
    name: String,
    /// Frames per second as After Effects counts them: 23.976, not 24000/1001.
    fps: f64,
    rate: FrameRate,
    size: (u32, u32),
    frames: i64,
    display_start: f64,
    /// Top first, as in the timeline panel.
    layers: Vec<Placed<'f, 'a>>,
}

impl<'f, 'a> Comp<'f, 'a> {
    fn new(item: &Item<'f, 'a>) -> Option<Self> {
        let comp = item.comp()?;
        let head = comp.header()?;
        let fps = head.time_base.frame_rate().filter(|f| *f > 0.0)?;
        Some(Comp {
            id: item.id()?,
            name: item.display_name().unwrap_or_default(),
            fps,
            rate: FrameRate::from_f64(fps),
            size: (head.width.into(), head.height.into()),
            frames: (comp.duration_ratio()?.to_f64()? * fps).round() as i64,
            display_start: head.display_start.and_then(|r| r.to_f64()).unwrap_or(0.0),
            layers: comp.layers().filter_map(|layer| Placed::new(layer)).collect(),
        })
    }
}

struct Placed<'f, 'a> {
    layer: Layer<'f, 'a>,
    head: LayerHeader,
    start: f64,
    stretch: f64,
}

impl<'f, 'a> Placed<'f, 'a> {
    fn new(layer: Layer<'f, 'a>) -> Option<Self> {
        let head = layer.header()?;
        let stretch = head.stretch_ratio()?.to_f64().filter(|s| *s != 0.0)?;
        Some(Placed { start: head.start.to_f64()?, layer, head, stretch })
    }
    fn footage(&self, items: &HashMap<u32, Item>) -> Option<Footage> {
        items.get(&self.head.source_id?)?.footage()
    }
    fn title(&self) -> bool {
        matches!(self.head.layer_type, LayerType::Text | LayerType::Shape)
    }
    /// It has a picture: not a null, a camera, a light or only sound.
    fn shown(&self, items: &HashMap<u32, Item>) -> bool {
        let source = || self.head.source_id.and_then(|id| items.get(&id)).is_some_and(|i| i.comp().is_some() || i.footage().is_some_and(|f| f.width > 0));
        !self.head.is_null_object() && (self.title() || (self.head.layer_type == LayerType::Av && source()))
    }
    /// First comp frame, and one past the last.
    fn range(&self, comp: &Comp, items: &HashMap<u32, Item>) -> Option<(i64, i64)> {
        let mut at = (self.head.in_point()?.to_f64()?, self.head.out_point()?.to_f64()?);
        let remapped = self.property("ADBE Time Remapping").is_some_and(|p| p.is_animated());
        let item = self.head.source_id.and_then(|id| items.get(&id));
        if let Some(length) = item.filter(|_| !remapped).and_then(|i| seconds(i, &i.footage()?)) {
            at = inside(at, self.start, self.stretch, length);
        }
        let (a, b) = (at.0 * comp.fps, at.1 * comp.fps);
        // Backwards, out comes first and is not shown itself. After Effects plays both a hair (under a
        // hundredth of a frame) before what the file says.
        let (from, to) = if self.stretch < 0.0 { ((b - 0.003).floor() as i64 + 1, (a - 0.003).ceil() as i64) } else { (a.round() as i64, b.round() as i64) };
        let (from, to) = (from.max(0), to.min(comp.frames));
        (to > from).then_some((from, to))
    }
    /// The layer's own time at a comp time, both in seconds.
    fn own(&self, t: f64) -> f64 {
        (t - self.start) / self.stretch
    }
    fn property(&self, name: &str) -> Option<Property<'f, 'a>> {
        property(&self.layer.properties()?, name)
    }
    fn transform(&self, name: &str) -> Option<Property<'f, 'a>> {
        match self.layer.properties()?.get("ADBE Transform Group")? {
            PropNode::Group(g) => property(&g, name),
            _ => None,
        }
    }
}

fn property<'f, 'a>(group: &PropGroup<'f, 'a>, name: &str) -> Option<Property<'f, 'a>> {
    match group.get(name)? {
        PropNode::Property(p) => Some(p),
        _ => None,
    }
}

/// What a layer plays: its rate as After Effects counts it, and exactly.
struct Source {
    fps: f64,
    rate: FrameRate,
}

#[allow(clippy::too_many_arguments)]
fn clip(comp: &Comp, l: &Placed, comps: &[Comp], (from, to, on): (i64, i64, bool), items: &HashMap<u32, Item>, index: &HashMap<u32, usize>, known: &mut HashMap<String, usize>, edit: &mut Edit) -> Option<Clip> {
    let mut effects = effects(&l.layer, &l.head);
    let adjustment = l.head.is_adjustment();
    if adjustment && effects.is_empty() {
        return None;
    }
    let item = l.head.source_id.and_then(|id| items.get(&id));
    let nested = l.head.source_id.and_then(|id| index.get(&id)).map(|i| (*i, &comps[*i]));
    let footage = item.and_then(|i| i.footage());
    let solid = footage.as_ref().is_some_and(|f| f.is_solid);
    let size = nested.map(|n| n.1.size).or(footage.as_ref().map(|f| (f.width, f.height)));
    let mut source = None;
    let (key, media) = if adjustment {
        ("adjustment".into(), Media::new(MediaKind::Generator("Adjustment layer".into()), "Adjustment layer"))
    } else if l.title() {
        let kind = if l.head.layer_type == LayerType::Text { "Text" } else { "Shape" };
        (kind.into(), Media::new(MediaKind::Generator(kind.into()), kind))
    } else if let Some((i, n)) = nested {
        source = Some(Source { fps: n.fps, rate: n.rate });
        (format!("comp {i}"), Media::new(MediaKind::Nested(i), &n.name))
    } else {
        let (id, item, f) = (l.head.source_id?, item?, footage.as_ref()?);
        let name = item.display_name().unwrap_or_default();
        if let Some([_, r, g, b]) = f.solid_argb {
            (format!("item {id}"), Media::new(MediaKind::Color([r, g, b, 1.0]), &name))
        } else {
            let m = file(item, f, &name, comp, edit, !known.contains_key(&format!("item {id}")));
            source = m.rate.map(|rate| Source { fps: if rate == comp.rate { comp.fps } else { rate.as_f64() }, rate });
            (format!("item {id}"), m)
        }
    };
    let name = l.layer.name().unwrap_or_else(|| media.name.clone());
    let m = *known.entry(key).or_insert_with(|| {
        edit.media.push(media);
        edit.media.len() - 1
    });
    let mut c = blank_clip(&name, m, from, to);
    c.enabled = on && !adjustment;
    c.src_in = Some(Tick::ZERO);
    if let Some(source) = source {
        timing(&mut c, l, comp, &source);
        if expression(l.property("ADBE Time Remapping")) {
            effects.push("Expression on Time Remap (its keys are used)".into());
        }
    }
    if !adjustment {
        c.motion.blend = (l.head.blend_mode != BlendMode::Normal).then(|| BLEND.iter().find(|b| b.0 == l.head.blend_mode.code()).map_or("other", |b| b.1).into());
        let fade = Curve::new(l.transform("ADBE Opacity"), &[100.0], [100.0; 3], 100.0);
        c.motion.opacity = moves(&c, comp, fade.moves(), 0.2, |t| [fade.at(l.own(t))[0]; 2]).filter(|a| !a.keys.is_empty() || a.value[0] != 100.0);
        if expression(l.transform("ADBE Opacity")) {
            effects.push("Expression on Opacity (its written value is used)".into());
        }
        if solid && size != Some(comp.size) {
            effects.push("Solid smaller or larger than the comp".into());
        } else if let Some(size) = size {
            place(&mut c, comp, l, items, comps, index, size, &mut effects);
        }
    }
    c.effects = effects;
    Some(c)
}

fn file(item: &Item, f: &Footage, name: &str, comp: &Comp, edit: &mut Edit, first: bool) -> Media {
    let mut m = Media::new(MediaKind::File, name);
    m.size = Some((f.width, f.height));
    m.path = f.path.clone().map(|p| match item.sequence_info() {
        // For numbered images the project keeps the folder.
        Some(s) if f.is_sequence => {
            let slash = if p.contains('\\') { '\\' } else { '/' };
            format!("{}{slash}{}", p.trim_end_matches(slash), s.nth_file_name(0).unwrap_or_default())
        }
        _ => p,
    });
    if let Some(p) = &m.path {
        m.name = file_name(p).into();
    } else if first {
        edit.notes.push(format!("placeholder without a file: {name}"));
    }
    m.still = f.native_frame_rate == 0;
    m.sequence = f.is_sequence && !m.still;
    if !m.still {
        let set = item.conform_frame_rate();
        let whole = f64::from(set.unwrap_or(f.native_frame_rate));
        // The project rounds the rate of a file, so 24 can be 23.976: then it is taken to be the comp's.
        m.rate = Some(if (whole - comp.fps).abs() < 1.0 { comp.rate } else { FrameRate::from_f64(whole) });
        m.duration = seconds(item, f).map(|d| Tick((d * TICKS).round() as i64));
        if set.is_some_and(|s| s != f.native_frame_rate) && first {
            edit.notes.push(format!("read at {whole} fps instead of the file's own {}, check its frames: {}", f.native_frame_rate, m.name));
        }
    }
    m
}

/// How long a file plays in After Effects, at the rate set for it.
fn seconds(item: &Item, f: &Footage) -> Option<f64> {
    let set = item.conform_frame_rate().map_or(1.0, |s| f64::from(f.native_frame_rate) / f64::from(s));
    f.duration.and_then(|d| d.to_f64()).map(|d| d * set).filter(|d| f.native_frame_rate != 0 && *d > 0.0)
}

/// After Effects ends a layer where its source ends, whatever the file says.
fn inside((a, b): (f64, f64), start: f64, stretch: f64, length: f64) -> (f64, f64) {
    let (x, y) = (start, start + length * stretch);
    let (low, high) = (x.min(y), x.max(y));
    (a.clamp(low, high), b.clamp(low, high))
}

/// The blending modes other formats have too, by the number in the file.
const BLEND: [(u8, &str); 9] = [(4, "add"), (5, "multiply"), (6, "screen"), (7, "overlay"), (8, "softlight"), (9, "hardlight"), (10, "darken"), (11, "lighten"), (26, "difference")];
const TICKS: f64 = 254_016_000_000.0;

/// Which source time the clip starts on and how fast it plays.
fn timing(c: &mut Clip, l: &Placed, comp: &Comp, source: &Source) {
    let remap = l.property("ADBE Time Remapping").filter(|p| p.is_animated()).map(|p| Curve::new(Some(p), &[0.0], [1.0; 3], 1.0));
    let n = c.len();
    let at: Vec<f64> = (0..n)
        .map(|i| l.own((c.rec_in + i) as f64 / comp.fps))
        .map(|t| remap.as_ref().map_or(t, |r| r.at(t)[0]) * source.fps)
        .collect();
    let (first, last) = (at[0], at[at.len() - 1]);
    let mut step = match (n, &remap) {
        (1, Some(_)) => 0.0,
        (1, None) => 1.0 / l.stretch,
        _ => (last - first) / (n - 1) as f64 * comp.fps / source.fps,
    };
    let even = |i: usize| first + (last - first) * i as f64 / (n - 1).max(1) as f64;
    c.ramp = at.iter().enumerate().any(|(i, v)| (v - even(i)).abs() > 0.05);
    if step.abs() < 1e-5 {
        c.hold = !c.ramp;
        step = 1.0;
    }
    if (step.abs() - 1.0).abs() < 1e-4 {
        step = step.signum();
    }
    c.reverse = step < 0.0;
    c.speed = step.abs();
    let mut start = if c.reverse { last } else { first };
    if (start - start.round()).abs() < 0.01 {
        start = start.round();
    }
    // Stay clear of the line between two source frames. Stretched backwards, a frame is entered from its end.
    if c.reverse && remap.is_none() {
        start -= 0.03;
    } else if c.is_retimed() {
        start += 0.01;
    }
    c.src_in = Some(if start.fract() == 0.0 { source.rate.tick_of(start.max(0.0) as i64) } else { Tick((start.max(0.0) * source.rate.frame_duration().0 as f64).round() as i64) });
}

/// Position, anchor, scale and rotation with the parents counted in.
#[allow(clippy::too_many_arguments)]
fn place(c: &mut Clip, comp: &Comp, l: &Placed, items: &HashMap<u32, Item>, comps: &[Comp], index: &HashMap<u32, usize>, size: (u32, u32), effects: &mut Vec<String>) {
    let mut chain = Vec::new();
    let mut next = Some(l);
    while let Some(p) = next.filter(|_| chain.len() < 64) {
        let size = p.head.source_id.and_then(|id| index.get(&id).map(|i| comps[*i].size).or_else(|| p.footage(items).map(|f| (f.width, f.height))));
        chain.push(Pose::new(p, size, comp));
        next = p.head.parent_id.and_then(|id| comp.layers.iter().find(|o| o.head.id == id));
    }
    for p in &chain {
        for name in &p.expressions {
            effects.push(format!("Expression on {name} (its written value is used)"));
        }
        if p.apart.is_some() {
            effects.push("Position in separate X and Y, check it".into());
        }
    }
    let moving = chain.iter().any(Pose::moves);
    let pose = |t: f64| chain.iter().rev().fold(None, |up: Option<[f64; 7]>, p| Some(p.at(t, up))).expect("a layer has a pose");
    let part = |near: f64, x: usize, y: usize| moves(c, comp, moving, near, |t| [pose(t)[x], pose(t)[y]]);
    let other = |a: &Anim, d: [f64; 2]| !a.keys.is_empty() || (a.value[0] - d[0]).abs() > 1e-6 || (a.value[1] - d[1]).abs() > 1e-6;
    let half = |s: (u32, u32)| [f64::from(s.0) / 2.0, f64::from(s.1) / 2.0];
    let anchor = part(0.1, 0, 1).filter(|a| other(a, half(size)));
    let position = part(0.1, 2, 3).filter(|a| anchor.is_some() || other(a, half(comp.size)));
    let scale = part(0.05, 4, 5).filter(|a| other(a, [100.0; 2]));
    let rotation = part(0.02, 6, 6).filter(|a| other(a, [0.0; 2]));
    (c.motion.anchor, c.motion.position, c.motion.scale, c.motion.rotation) = (anchor, position, scale, rotation);
}

struct Pose<'p, 'f, 'a> {
    layer: &'p Placed<'f, 'a>,
    anchor: Curve,
    position: Curve,
    /// X and Y on their own.
    apart: Option<[Curve; 2]>,
    scale: Curve,
    rotation: Curve,
    expressions: Vec<&'static str>,
}

impl<'p, 'f, 'a> Pose<'p, 'f, 'a> {
    fn new(layer: &'p Placed<'f, 'a>, size: Option<(u32, u32)>, comp: &Comp) -> Self {
        let get = |name| layer.transform(name);
        let centre = [f64::from(comp.size.0) / 2.0, f64::from(comp.size.1) / 2.0, 0.0];
        // The anchor is kept as a part of the source size; a speed on it is counted in heights.
        let (middle, by, height) = size.map_or(([0.0; 3], [1.0; 3], 1.0), |(w, h)| ([f64::from(w) / 2.0, f64::from(h) / 2.0, 0.0], [f64::from(w), f64::from(h), 1.0], f64::from(h)));
        let written = |name| get(name).is_some_and(|p| p.is_animated() || p.flags().is_some_and(|f| f & 2 == 0));
        let apart = (written("ADBE Position_0") || written("ADBE Position_1")).then(|| {
            [("ADBE Position_0", centre[0]), ("ADBE Position_1", centre[1])].map(|(name, d)| Curve::new(get(name).filter(|_| written(name)), &[d], [1.0; 3], 1.0))
        });
        let named = [("ADBE Anchor Point", "Anchor Point"), ("ADBE Position", "Position"), ("ADBE Position_0", "X Position"), ("ADBE Position_1", "Y Position"), ("ADBE Scale", "Scale"), ("ADBE Rotate Z", "Rotation")];
        Pose {
            layer,
            anchor: Curve::new(get("ADBE Anchor Point"), &middle, by, height),
            position: Curve::new(get("ADBE Position"), &centre, [1.0; 3], 1.0),
            apart,
            scale: Curve::new(get("ADBE Scale"), &[100.0; 3], [100.0; 3], 100.0),
            rotation: Curve::new(get("ADBE Rotate Z"), &[0.0], [1.0; 3], 1.0),
            expressions: named.into_iter().filter(|n| expression(get(n.0))).map(|n| n.1).collect(),
        }
    }
    fn moves(&self) -> bool {
        [&self.anchor, &self.position, &self.scale, &self.rotation].into_iter().chain(self.apart.iter().flatten()).any(Curve::moves)
    }
    /// Anchor, position, scale and rotation at a comp time, inside the pose of the parent.
    fn at(&self, t: f64, up: Option<[f64; 7]>) -> [f64; 7] {
        let t = self.layer.own(t);
        let (a, p, s, r) = (self.anchor.at(t), self.position.at(t), self.scale.at(t), self.rotation.at(t)[0]);
        let p = self.apart.as_ref().map_or([p[0], p[1]], |[x, y]| [x.at(t)[0], y.at(t)[0]]);
        let Some(up) = up else { return [a[0], a[1], p[0], p[1], s[0], s[1], r] };
        let (x, y) = ((p[0] - up[0]) * up[4] / 100.0, (p[1] - up[1]) * up[5] / 100.0);
        let (sin, cos) = up[6].to_radians().sin_cos();
        [a[0], a[1], up[2] + x * cos - y * sin, up[3] + x * sin + y * cos, s[0] * up[4] / 100.0, s[1] * up[5] / 100.0, r + up[6]]
    }
}

fn expression(p: Option<Property>) -> bool {
    p.and_then(|p| p.expression_enabled()) == Some(true)
}

/// Effects that are on, then masks, mattes and 3D, by name.
fn effects(layer: &Layer, head: &LayerHeader) -> Vec<String> {
    // The color setup of a comp this tool built is made again from the files.
    let built = layer.chunk().child(b"cmta").and_then(|c| c.bytes()).is_some_and(|b| b.starts_with(b"vcm"));
    let ours = |name: &str| built && matches!(name, "ADBE OCIO Color Space Transform" | "ADBE OCIO Display Transform");
    let mut list: Vec<String> = Vec::new();
    if head.is_effects_enabled() {
        list.extend(layer.effects().iter().filter(|e| e.enabled() != Some(false) && !ours(e.match_name())).map(|e| e.display_name().unwrap_or_else(|| e.match_name().into())));
    }
    for (on, name) in [(!layer.masks().is_empty(), "Mask"), (layer.track_matte().is_some(), "Track matte"), (head.is_three_d(), "3D layer")] {
        if on {
            list.push(name.into());
        }
    }
    list
}

/// A property over the layer's own time.
struct Curve {
    still: Vec<f64>,
    keys: Vec<Key>,
}

struct Key {
    t: f64,
    v: Vec<f64>,
    hold: bool,
    /// Speed and influence before and after the key, one per component (one for all on a path); `None` on a straight side.
    before: Vec<Option<(f64, f64)>>,
    after: Vec<Option<(f64, f64)>>,
    /// The handles of a path in space.
    path: Option<[Vec<f64>; 2]>,
}

impl Curve {
    /// `by` takes stored numbers to the ones After Effects shows, `speed` does it for speeds.
    fn new(p: Option<Property>, default: &[f64], by: [f64; 3], speed: f64) -> Curve {
        let sized = |v: Vec<f64>| -> Vec<f64> { v.iter().zip(by).map(|(v, b)| v * b).collect() };
        let still = p.as_ref().and_then(|p| p.static_value()).map(sized).filter(|v| v.len() >= default.len()).unwrap_or_else(|| default.to_vec());
        let scale = p.as_ref().and_then(|p| p.time_scale()).unwrap_or(0);
        let key = |k: Keyframe| {
            let eases = k.ease_components()?;
            let side = |i: Option<Interpolation>, f: &dyn Fn(&craft_aep::KeyEase) -> (f64, f64)| -> Vec<_> { eases.iter().map(|e| (i == Some(Interpolation::Bezier)).then(|| f(e))).collect() };
            Some(Key {
                t: k.seconds(scale)?,
                v: sized(k.value()?),
                hold: k.interpolation_out()? == Interpolation::Hold,
                before: side(k.interpolation_in(), &|e| (e.in_speed * speed, e.in_influence)),
                after: side(k.interpolation_out(), &|e| (e.out_speed * speed, e.out_influence)),
                path: k.spatial().map(|s| [sized(s.in_tangent), sized(s.out_tangent)]),
            })
        };
        let mut keys: Vec<Key> = p.as_ref().and_then(|p| p.keys()).into_iter().flat_map(|k| k.keyframes().filter_map(key).collect::<Vec<_>>()).filter(|k| k.v.len() >= default.len()).collect();
        keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        Curve { still, keys }
    }
    fn moves(&self) -> bool {
        self.keys.len() > 1
    }
    fn at(&self, t: f64) -> Vec<f64> {
        let (Some(first), Some(last)) = (self.keys.first(), self.keys.last()) else { return self.still.clone() };
        if t <= first.t {
            return first.v.clone();
        }
        let Some(i) = self.keys.iter().position(|k| k.t > t) else { return last.v.clone() };
        let (a, b) = (&self.keys[i - 1], &self.keys[i]);
        if a.hold {
            return a.v.clone();
        }
        if let (Some([_, out]), Some([back, _])) = (&a.path, &b.path) {
            let path = Path::new(&a.v, out, back, &b.v);
            return path.at(eased(a, b, 0, 0.0, path.length(), t));
        }
        (0..a.v.len()).map(|n| eased(a, b, n, a.v[n], b.v[n], t)).collect()
    }
}

/// The value between two keys. A straight side pulls along the line between them, with a sixth of
/// the time, as After Effects reports it.
fn eased(a: &Key, b: &Key, n: usize, from: f64, to: f64, t: f64) -> f64 {
    let (out, back) = (a.after.get(n).copied().flatten(), b.before.get(n).copied().flatten());
    let whole = b.t - a.t;
    let x = (t - a.t) / whole;
    if out.is_none() && back.is_none() {
        return from + (to - from) * x;
    }
    let line = ((to - from) / whole, 1.0 / 6.0);
    let ((s1, i1), (s2, i2)) = (out.unwrap_or(line), back.unwrap_or(line));
    let (i1, i2) = (i1.clamp(0.0, 1.0), i2.clamp(0.0, 1.0));
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..50 {
        let u = (low + high) / 2.0;
        if bezier(0.0, i1, 1.0 - i2, 1.0, u) < x { low = u } else { high = u }
    }
    bezier(from, from + s1 * i1 * whole, to - s2 * i2 * whole, to, low)
}

fn bezier(a: f64, b: f64, c: f64, d: f64, u: f64) -> f64 {
    let w = 1.0 - u;
    w * w * w * a + 3.0 * w * w * u * b + 3.0 * w * u * u * c + u * u * u * d
}

/// A path between two keys, walked by its length.
struct Path {
    /// Length so far, and the point.
    points: Vec<(f64, Vec<f64>)>,
}

impl Path {
    fn new(a: &[f64], out: &[f64], back: &[f64], b: &[f64]) -> Path {
        let straight = out.iter().chain(back).all(|v| *v == 0.0);
        let steps = if straight { 1 } else { 200 };
        let mut points: Vec<(f64, Vec<f64>)> = vec![(0.0, a.to_vec())];
        for i in 1..=steps {
            let u = i as f64 / steps as f64;
            let p: Vec<f64> = (0..a.len()).map(|n| bezier(a[n], a[n] + out[n], b[n] + back[n], b[n], u)).collect();
            let last = &points[i - 1];
            let d = last.1.iter().zip(&p).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt();
            points.push((last.0 + d, p));
        }
        Path { points }
    }
    fn length(&self) -> f64 {
        self.points[self.points.len() - 1].0
    }
    fn at(&self, d: f64) -> Vec<f64> {
        let i = self.points.iter().position(|p| p.0 > d).unwrap_or(self.points.len() - 1).max(1);
        let ((da, a), (db, b)) = (&self.points[i - 1], &self.points[i]);
        let x = if db > da { (d - da) / (db - da) } else { 0.0 };
        a.iter().zip(b).map(|(a, b)| a + (b - a) * x).collect()
    }
}

/// A move read at every frame of the clip, as keys at media times.
fn moves(c: &Clip, comp: &Comp, moving: bool, near: f64, at: impl Fn(f64) -> [f64; 2]) -> Option<Anim> {
    let n = if moving { c.len() } else { 1 };
    let list: Vec<[f64; 2]> = (0..n).map(|i| at((c.rec_in + i) as f64 / comp.fps)).collect();
    let keys = fewest(&list, near);
    let when = |f: usize| c.src_in.unwrap_or(Tick::ZERO) + scale(comp.rate.tick_of(if c.reverse { c.len() - f as i64 } else { f as i64 }), c.speed);
    let mut timed: Vec<_> = if keys.len() > 1 { keys.iter().map(|f| (when(*f), list[*f])).collect() } else { vec![] };
    timed.sort_by_key(|k| k.0);
    Some(Anim { value: list[0], keys: timed, eased: false })
}

/// The fewest straight lines through every frame's value, so curves come through too.
fn fewest(list: &[[f64; 2]], near: f64) -> Vec<usize> {
    let mut keep = vec![0, list.len() - 1];
    let mut open = vec![(0, list.len() - 1)];
    while let Some((a, b)) = open.pop() {
        let off = |i: usize| (0..2).map(|k| (list[i][k] - (list[a][k] + (list[b][k] - list[a][k]) * (i - a) as f64 / (b - a) as f64)).abs()).fold(0.0, f64::max);
        let far = (a + 1..b).map(|i| (off(i), i)).fold((near, 0), |m, v| if v.0 > m.0 { v } else { m });
        if far.1 > 0 {
            keep.push(far.1);
            open.extend([(a, far.1), (far.1, b)]);
        }
    }
    keep.sort();
    keep.dedup();
    if let [a, b] = keep[..] {
        if (0..2).all(|k| (list[a][k] - list[b][k]).abs() <= near) {
            keep.pop();
        }
    }
    keep
}

#[cfg(test)]
mod tests {
    use super::inside;

    #[test]
    fn a_layer_ends_where_its_source_ends() {
        // Two seconds of pictures from 4 s on.
        assert_eq!(inside((4.0, 9.0), 4.0, 1.0, 2.0), (4.0, 6.0));
        assert_eq!(inside((4.5, 5.5), 4.0, 1.0, 2.0), (4.5, 5.5));
        assert_eq!(inside((3.0, 9.0), 4.0, 2.0, 2.0), (4.0, 8.0));
        // Backwards the layer runs from its start down.
        assert_eq!(inside((6.0, 1.0), 6.0, -1.0, 2.0), (6.0, 4.0));
    }
}

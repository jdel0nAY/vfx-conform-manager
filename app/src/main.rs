//! The window. Every decision is made in `vcm-core`; this only passes clicks in and results out.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use vcm_core::job::{Job, View, Written};
use vcm_core::refcheck::Bars;
use vcm_core::screen::{Image, Screen};
use vcm_core::{ReadOptions, Result, prep::PrepOptions};

#[derive(Default)]
struct App {
    job: Arc<Mutex<Option<Job>>>,
    stop: Arc<AtomicBool>,
    /// Pictures for the viewer and for the timeline, apart from the job so they keep coming while it works.
    screen: Arc<Mutex<Option<Screen>>>,
    thumbs: Arc<Mutex<Option<Screen>>>,
    /// The last thing written, so "Show" can only open what this app made.
    last: Mutex<Option<PathBuf>>,
    /// The production's format file (eggz-conform.json beside the open edit), for shot numbering.
    format: Mutex<Option<vcm_core::format::Format>>,
    /// The same, as the window shows it.
    format_file: Mutex<Option<vcm_core::format::FormatView>>,
}

/// The format file found beside the open edit, if any.
#[tauri::command]
fn format_file(state: State<App>) -> Option<vcm_core::format::FormatView> {
    state.format_file.lock().unwrap().clone()
}

/// Run on a worker thread with the open job, so the window never freezes.
async fn work<T: Send + 'static>(app: AppHandle, f: impl FnOnce(&mut Option<Job>, &dyn Fn(i64, i64) -> bool) -> Result<T> + Send + 'static) -> Result<T> {
    let state = app.state::<App>();
    let (job, stop) = (state.job.clone(), state.stop.clone());
    stop.store(false, Ordering::Relaxed);
    tauri::async_runtime::spawn_blocking(move || {
        let mut job = job.lock().map_err(|_| "the last action crashed; open the edit again")?;
        let tick = |done: i64, total: i64| {
            let _ = app.emit("progress", (done, total));
            !stop.load(Ordering::Relaxed)
        };
        f(&mut job, &tick)
    })
    .await
    .map_err(|_| "this edit could not be processed; please report the file type".to_string())?
}

fn opened(job: &mut Option<Job>) -> Result<&mut Job> {
    job.as_mut().ok_or("open an edit first".into())
}

/// Change the job, then hand the viewers their new copy.
async fn change(app: AppHandle, f: impl FnOnce(&mut Option<Job>, &dyn Fn(i64, i64) -> bool) -> Result<()> + Send + 'static) -> Result<View> {
    let state = app.state::<App>();
    let views = [state.screen.clone(), state.thumbs.clone()];
    work(app.clone(), move |job, tick| {
        f(job, tick)?;
        let j = opened(job)?;
        for v in views {
            *v.lock().map_err(|_| "the viewer crashed; open the edit again")? = Some(j.screen());
        }
        Ok(j.view())
    })
    .await
}

#[tauri::command]
async fn open(app: AppHandle, paths: Vec<PathBuf>) -> Result<View> {
    // The production's settings travel with the edit: a broken or newer file stops the open with a sentence.
    let found = match paths.first() {
        Some(p) => vcm_core::format::beside(p)?,
        None => None,
    };
    *app.state::<App>().format.lock().unwrap() = found.as_ref().map(|(_, f)| f.clone());
    *app.state::<App>().format_file.lock().unwrap() = found.as_ref().map(|(p, f)| f.view(p));
    let asked = found.as_ref().map(|(_, f)| f.read_options()).unwrap_or_default();
    change(app, move |job, _| {
        let app = job.as_ref().map(Job::app).unwrap_or_default();
        let mut new = Job::open(&paths, asked)?;
        new.set_app(app);
        *job = Some(new);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn set_sequence(app: AppHandle, seq: usize) -> Result<View> {
    change(app, move |job, _| opened(job)?.set_sequence(seq)).await
}

#[tauri::command]
async fn set_media(app: AppHandle, path: Option<PathBuf>) -> Result<View> {
    change(app, move |job, _| opened(job)?.set_media(path.as_deref())).await
}

/// Every folder with new shots, in order; none goes back to the original footage.
#[tauri::command]
async fn set_shots(app: AppHandle, paths: Vec<PathBuf>, handles: i64) -> Result<View> {
    change(app, move |job, tick| opened(job)?.set_shots(&paths, handles.max(0), tick)).await
}

/// `files` go on the clips; without any, `original` says whether the footage or the names decide.
#[tauri::command]
async fn remap(app: AppHandle, clips: Vec<(usize, usize)>, files: Vec<String>, original: bool) -> Result<View> {
    change(app, move |job, _| {
        let j = opened(job)?;
        if !files.is_empty() {
            j.replace(&clips, &files)
        } else if original {
            j.restore(&clips)
        } else {
            j.automatic(&clips)
        }
    })
    .await
}

/// The color space of files or whole folders; none goes back to what the files say.
#[tauri::command]
async fn set_space(app: AppHandle, places: Vec<String>, space: Option<String>) -> Result<View> {
    change(app, move |job, _| opened(job)?.set_space(&places, space.as_deref())).await
}

#[tauri::command]
async fn set_look(app: AppHandle, view: String) -> Result<View> {
    change(app, move |job, _| opened(job)?.set_view(&view)).await
}

/// The show's own OpenColorIO config; none for the built-in one.
#[tauri::command]
async fn set_ocio(app: AppHandle, path: Option<String>) -> Result<View> {
    change(app, move |job, _| {
        let gone = opened(job)?.set_config(path.as_deref())?;
        if gone.is_empty() { Ok(()) } else { Err(format!("this config does not have some of your choices, so they were dropped: {}", gone.join(", "))) }
    })
    .await
}

/// No paths removes the movie. Several go to the sequences they are named after.
#[tauri::command]
async fn set_reference(app: AppHandle, paths: Vec<String>, top: u32, bottom: u32) -> Result<View> {
    change(app, move |job, tick| {
        let j = opened(job)?;
        if paths.is_empty() {
            return j.set_reference(None, tick);
        }
        let lost = j.set_references(&paths, Bars { top, bottom }, tick)?;
        if lost.is_empty() { Ok(()) } else { Err(format!("no sequence is named like {}. Open the sequence and drop its movie alone", lost.join(", "))) }
    })
    .await
}

/// What is open now, for after a change that only partly worked.
#[tauri::command]
async fn view(app: AppHandle) -> Result<View> {
    change(app, |_, _| Ok(())).await
}

#[tauri::command]
async fn set_known(app: AppHandle, fps: Option<f64>, size: Option<(u32, u32)>) -> Result<View> {
    if size.is_some_and(|(w, h)| !(16..=16384).contains(&w) || !(16..=16384).contains(&h)) {
        return Err("a picture is between 16 and 16384 pixels wide and high".into());
    }
    change(app, move |job, tick| opened(job)?.set_known(ReadOptions { rate: fps.map(vcm_core::job::typed_rate), size }, tick)).await
}

/// Which app the checks are for.
#[tauri::command]
async fn set_app(app: AppHandle, target: vcm_core::App) -> Result<View> {
    change(app, move |job, _| {
        opened(job)?.set_app(target);
        Ok(())
    })
    .await
}

/// Width and height as two little-endian numbers, then the pixels, for each picture.
fn pack(images: &[Image]) -> tauri::ipc::Response {
    let mut out = Vec::new();
    for i in images {
        out.extend(i.width.to_le_bytes());
        out.extend(i.height.to_le_bytes());
        out.extend(&i.rgba);
    }
    tauri::ipc::Response::new(out)
}

async fn look(screen: Arc<Mutex<Option<Screen>>>, f: impl FnOnce(&mut Screen) -> Result<Vec<Image>> + Send + 'static) -> Result<tauri::ipc::Response> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut s = screen.lock().map_err(|_| "the viewer crashed; open the edit again")?;
        f(s.as_mut().ok_or("open an edit first")?).map(|v| pack(&v))
    })
    .await
    .map_err(|_| "this picture could not be made".to_string())?
}

/// The edit, the edit with its original footage and the reference movie at the same frame, as asked. `seq` guards against a late answer.
#[tauri::command]
async fn picture(state: State<'_, App>, seq: usize, frame: i64, width: u32, edit: bool, original: bool, reference: bool) -> Result<tauri::ipc::Response> {
    look(state.screen.clone(), move |s| {
        if s.seq != seq {
            return Err("the sequence changed".into());
        }
        let mut v = Vec::new();
        if edit {
            v.push(s.edit(frame, width.clamp(64, 1920))?);
        }
        if original {
            v.push(s.original(frame, width.clamp(64, 1920))?);
        }
        if reference {
            v.extend(s.reference(frame, width.clamp(64, 1920)));
        }
        Ok(v)
    })
    .await
}

#[tauri::command]
async fn thumb(state: State<'_, App>, seq: usize, track: usize, clip: usize) -> Result<tauri::ipc::Response> {
    look(state.thumbs.clone(), move |s| if s.seq == seq { Ok(s.thumb(track, clip, 54).into_iter().collect()) } else { Err("the sequence changed".into()) }).await
}

/// Small panel or wide window with the viewer, kept on the screen it is on.
#[tauri::command]
fn widen(window: tauri::WebviewWindow, wide: bool) -> Result<()> {
    let say = |e: tauri::Error| e.to_string();
    let scale = window.scale_factor().map_err(say)?;
    let (mut w, mut h) = if wide { (1180.0, 740.0) } else { (420.0, 640.0) };
    if window.is_maximized().unwrap_or(false) {
        window.unmaximize().map_err(say)?;
    }
    if let Some(m) = window.current_monitor().map_err(say)? {
        let (mp, ms) = (m.position().to_logical::<f64>(scale), m.size().to_logical::<f64>(scale));
        (w, h) = (f64::min(w, ms.width - 20.0), f64::min(h, ms.height - 90.0));
        let p = window.outer_position().map_err(say)?.to_logical::<f64>(scale);
        let (x, y) = (p.x.min(mp.x + ms.width - w - 10.0).max(mp.x), p.y.min(mp.y + ms.height - h - 80.0).max(mp.y));
        if (x, y) != (p.x, p.y) {
            window.set_position(tauri::LogicalPosition::new(x, y)).map_err(say)?;
        }
    }
    window.set_size(tauri::LogicalSize::new(w, h)).map_err(say)
}

#[tauri::command]
async fn build(app: AppHandle, target: vcm_core::App, seqs: Vec<usize>, out: Option<PathBuf>, every: bool) -> Result<Written> {
    let w = work(app.clone(), move |job, _| {
        let j = opened(job)?;
        j.write_for(target, &out.unwrap_or_else(|| j.default_root()), &seqs, every)
    })
    .await?;
    remember(&app, &w.file);
    Ok(w)
}

/// Step and digits of the shot numbers: the format file's, else 10 and 4.
fn numbering(app: &AppHandle) -> (i64, usize) {
    let d = PrepOptions::default();
    match app.state::<App>().format.lock().unwrap().as_ref() {
        Some(f) => (f.step.unwrap_or(d.step), f.pad.unwrap_or(d.pad)),
        None => (d.step, d.pad),
    }
}

#[tauri::command]
async fn build_prep(app: AppHandle, seqs: Vec<usize>, out: Option<PathBuf>, prefix: String, handles: i64) -> Result<Written> {
    let (step, pad) = numbering(&app);
    let w = work(app.clone(), move |job, tick| {
        let j = opened(job)?;
        j.write_prep(&out.unwrap_or_else(|| j.default_root()), &seqs, &PrepOptions { prefix, handles: handles.max(0), step, pad }, tick)
    })
    .await?;
    remember(&app, &w.file);
    Ok(w)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn build_movies(app: AppHandle, seqs: Vec<usize>, out: Option<PathBuf>, prefix: String, handles: i64, stringout: bool, shots: bool, h264: bool, prores: bool) -> Result<Written> {
    let (step, pad) = numbering(&app);
    let w = work(app.clone(), move |job, tick| {
        let j = opened(job)?;
        j.write_exports(&out.unwrap_or_else(|| j.default_root()), &seqs, &vcm_core::export::Options { stringout, shots, h264, prores, handles: handles.max(0), prefix, step, pad }, tick)
    })
    .await?;
    remember(&app, &w.file);
    Ok(w)
}

fn remember(app: &AppHandle, file: &Path) {
    if let Ok(mut last) = app.state::<App>().last.lock() {
        *last = Some(file.into());
    }
}

#[tauri::command]
fn stop(state: State<App>) {
    state.stop.store(true, Ordering::Relaxed);
}

#[tauri::command]
fn show_last(app: AppHandle, state: State<App>) -> Result<()> {
    let last = state.last.lock().ok().and_then(|l| l.clone()).ok_or("nothing written yet")?;
    app.opener().reveal_item_in_dir(last).map_err(|e| e.to_string())
}

/// `edit`, `folder`, `ocio` or `movie`; empty when the person cancels. Edits and movies can be several.
#[tauri::command]
async fn pick(app: AppHandle, what: String) -> Result<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let d = app.dialog().file();
        let picked = match what.as_str() {
            "edit" => d.add_filter("Edits", &["edl", "xml", "fcpxml", "aaf", "otio", "prproj", "aep", "aepx"]).blocking_pick_files(),
            "ocio" => d.add_filter("OpenColorIO configs", &["ocio", "ocioz"]).blocking_pick_file().map(|f| vec![f]),
            "movie" => d.add_filter("Movies", &["mov", "mp4", "mxf", "m4v", "avi", "mkv"]).blocking_pick_files(),
            _ => d.blocking_pick_folder().map(|f| vec![f]),
        };
        picked.unwrap_or_default().into_iter().map(|p| p.into_path().map(|p| p.display().to_string()).map_err(|e| e.to_string())).collect()
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Edits given on the command line, as "Open with" does.
#[tauri::command]
fn first() -> Vec<PathBuf> {
    std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.is_file()).collect()
}

#[tauri::command]
fn is_folder(path: PathBuf) -> bool {
    path.is_dir()
}

fn main() {
    let run = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(App::default())
        .invoke_handler(tauri::generate_handler![format_file, view, picture, thumb, widen, open, set_sequence, set_media, set_reference, set_shots, remap, set_space, set_look, set_ocio, set_known, set_app, build, build_prep, build_movies, stop, show_last, pick, first, is_folder])
        .run(tauri::generate_context!());
    if let Err(e) = run {
        eprintln!("the window could not start: {e}");
        std::process::exit(1);
    }
}

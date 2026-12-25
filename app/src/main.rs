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
use vcm_core::{FrameRate, ReadOptions, Result, prep::PrepOptions};

#[derive(Default)]
struct App {
    job: Arc<Mutex<Option<Job>>>,
    stop: Arc<AtomicBool>,
    /// The last thing written, so "Show" can only open what this app made.
    last: Mutex<Option<PathBuf>>,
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

#[tauri::command]
async fn open(app: AppHandle, path: PathBuf) -> Result<View> {
    work(app, move |job, _| {
        let new = Job::open(&path, ReadOptions::default())?;
        Ok(job.insert(new).view())
    })
    .await
}

#[tauri::command]
async fn set_sequence(app: AppHandle, seq: usize) -> Result<View> {
    work(app, move |job, _| {
        let j = opened(job)?;
        j.set_sequence(seq)?;
        Ok(j.view())
    })
    .await
}

#[tauri::command]
async fn set_media(app: AppHandle, path: Option<PathBuf>) -> Result<View> {
    work(app, move |job, _| {
        let j = opened(job)?;
        j.set_media(path.as_deref())?;
        Ok(j.view())
    })
    .await
}

#[tauri::command]
async fn set_reference(app: AppHandle, path: Option<String>, top: u32, bottom: u32) -> Result<View> {
    work(app, move |job, tick| {
        let j = opened(job)?;
        j.set_reference(path.as_deref().map(|p| (p, Bars { top, bottom })), tick)?;
        Ok(j.view())
    })
    .await
}

#[tauri::command]
async fn set_rate(app: AppHandle, fps: f64) -> Result<View> {
    work(app, move |job, _| {
        let j = opened(job)?;
        j.set_known(ReadOptions { rate: Some(FrameRate::from_f64(fps)), size: None })?;
        Ok(j.view())
    })
    .await
}

#[tauri::command]
async fn build_ae(app: AppHandle, out: Option<PathBuf>) -> Result<Written> {
    let w = work(app.clone(), move |job, _| {
        let j = opened(job)?;
        j.write_ae(&out.unwrap_or_else(|| j.default_root()))
    })
    .await?;
    remember(&app, &w.file);
    Ok(w)
}

#[tauri::command]
async fn build_prep(app: AppHandle, out: Option<PathBuf>, prefix: String, handles: i64) -> Result<Written> {
    let w = work(app.clone(), move |job, tick| {
        let j = opened(job)?;
        j.write_prep(&out.unwrap_or_else(|| j.default_root()), &PrepOptions { prefix, handles: handles.max(0) }, tick)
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

/// `edit`, `folder` or `movie`; `None` when the person cancels.
#[tauri::command]
async fn pick(app: AppHandle, what: String) -> Result<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let d = app.dialog().file();
        let picked = match what.as_str() {
            "edit" => d.add_filter("Edits", &["edl", "xml", "fcpxml", "aaf", "otio"]).blocking_pick_file(),
            "movie" => d.add_filter("Movies", &["mov", "mp4", "mxf", "m4v", "avi", "mkv"]).blocking_pick_file(),
            _ => d.blocking_pick_folder(),
        };
        picked.map(|p| p.into_path().map(|p| p.display().to_string()).map_err(|e| e.to_string())).transpose()
    })
    .await
    .map_err(|e| e.to_string())?
}

/// An edit given on the command line, as "Open with" does.
#[tauri::command]
fn first() -> Option<PathBuf> {
    std::env::args_os().nth(1).map(PathBuf::from).filter(|p| p.is_file())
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
        .invoke_handler(tauri::generate_handler![open, set_sequence, set_media, set_reference, set_rate, build_ae, build_prep, stop, show_last, pick, first, is_folder])
        .run(tauri::generate_context!());
    if let Err(e) = run {
        eprintln!("the window could not start: {e}");
        std::process::exit(1);
    }
}

use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config::{Options, ViewMode};
use crate::exif;
use crate::filelist::FileList;
use crate::format::expand_format;
use crate::image_loader::{DecodedImage, ImageLoader, LoadedImage};
use crate::keybindings::{self, KeyMap};
use crate::renderer::Renderer;
use crate::thumbnail::ThumbnailView;
use crate::transforms;
use crate::window;

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread;

pub const SLIDESHOW_TIMER_ID: usize = 1;
pub const ANIMATION_TIMER_ID: usize = 2;
const DEFAULT_WIDTH: u32 = 800;
const DEFAULT_HEIGHT: u32 = 600;
pub const WM_REMOTE_IMAGE: u32 = WM_USER + 2;
pub const WM_IMAGE_LOADED: u32 = WM_USER + 3;
pub const WM_FILE_DISCOVERED: u32 = WM_USER + 4;
/// Posted by the mpv wakeup callback; the UI thread then drains mpv events.
pub const WM_MPV_WAKEUP: u32 = WM_USER + 5;
/// Posted when an `--info` command for a video has finished.
pub const WM_INFO_READY: u32 = WM_USER + 6;

/// Load id, path, decode result and the `--info` command's output.
type ImageLoadMessage = (u64, PathBuf, Result<DecodedImage, String>, Option<String>);
/// Load id and the `--info` command's output for a video.
type InfoMessage = (u64, Option<String>);

mod animation;
mod file_operations;
mod info;
mod loading;
mod modes;
mod navigation;
mod rendering;
mod video;
pub use modes::run;
pub use video::{ROTATE_SAVE_MESSAGE, WALLPAPER_MESSAGE};

fn slideshow_timer_ms(delay: Option<f64>) -> Option<u32> {
    let delay = delay?;
    let ms = (delay * 1000.0) as u32;
    (ms > 0).then_some(ms)
}

/// Move a file without ever replacing an existing target.
///
/// Same-volume moves are a single MoveFileExW without
/// MOVEFILE_REPLACE_EXISTING. Cross-volume moves copy with
/// COPY_FILE_FAIL_IF_EXISTS, then delete the source; if that delete fails the
/// copy is removed, so a reported success always means the source is gone.
fn move_file(path: &Path, target: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
    use windows::core::PCWSTR;

    const ERROR_NOT_SAME_DEVICE: i32 = 17;
    let to_io = |e: windows::core::Error| io::Error::from_raw_os_error(e.code().0 & 0xFFFF);
    let path = crate::paths::verbatim(path)?;
    let target = crate::paths::verbatim(target)?;
    let from = crate::paths::wide(&path);
    let to = crate::paths::wide(&target);

    match unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
    .map_err(to_io)
    {
        Err(e) if e.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE) => {
            copy_then_delete(&path, &target)
        }
        other => other,
    }
}

/// The cross-volume half of [`move_file`]: copy without replacing, then
/// delete the source, removing the copy again if that delete fails.
fn copy_then_delete(path: &Path, target: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::CopyFileW;
    use windows::core::PCWSTR;

    let from = crate::paths::wide(path);
    let to = crate::paths::wide(target);
    unsafe { CopyFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), true) }
        .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))?;
    if let Err(remove_error) = std::fs::remove_file(path) {
        let _ = std::fs::remove_file(target);
        return Err(remove_error);
    }
    Ok(())
}

pub struct AppState {
    pub options: Options,
    pub filelist: FileList,
    pub renderer: Renderer,
    pub metrics: crate::metrics::PerformanceMetrics,
    pub current_image: Option<LoadedImage>,
    /// Playback state when the current image is an animated GIF
    animation: Option<crate::animation::Player>,
    pub current_exif: Option<exif::ExifInfo>,
    pub hwnd: HWND,

    pub zoom: f64,
    pub pan_x: f64,
    pub pan_y: f64,
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub mode: ViewMode,
    pub paused: bool,
    pub is_fullscreen: bool,
    pub saved_rect: RECT,

    // Drag state
    pub drag_start: Option<(i32, i32)>,
    pub drag_pan_start: (f64, f64),

    // DPI
    pub dpi_scale: f32,

    // Caption
    pub current_caption: Option<String>,

    // Keybindings
    pub keybindings: KeyMap,

    // Numbered actions (action1..action9)
    pub numbered_actions: Vec<Option<String>>,

    // Thumbnail mode
    pub thumbnail_view: Option<ThumbnailView>,
    image_load_tx: mpsc::Sender<ImageLoadMessage>,
    image_load_rx: Receiver<ImageLoadMessage>,
    load_cancel: Arc<AtomicU64>,
    remote_image_tx: mpsc::Sender<Result<crate::filelist::FehFile, String>>,
    remote_image_rx: Receiver<Result<crate::filelist::FehFile, String>>,
    /// A found file, or `None` once the recursive scan has finished.
    discovery_tx: mpsc::Sender<Option<crate::filelist::FehFile>>,
    discovery_rx: Receiver<Option<crate::filelist::FehFile>>,
    /// `-r` scan still running: the first image and the slideshow wait for it.
    pub scanning: bool,
    next_load_id: u64,
    pub(crate) watcher: Option<crate::filewatcher::WatcherHandle>,
    pub(crate) background_cancel: Arc<AtomicBool>,
    pub(crate) worker_handles: Vec<thread::JoinHandle<()>>,
    /// Files taken out of the list with `d`: a reload or rescan must not
    /// bring them back.
    pub(crate) removed_from_list: std::collections::HashSet<PathBuf>,
    window_width: u32,
    window_height: u32,
    /// Shown in the filename bar in place of the image (load errors, video messages).
    pub status_message: Option<String>,
    /// True while the current file is a video (whether or not mpv is available).
    video_active: bool,
    /// The video last handed to mpv (playing, ended or failed). File-discovery
    /// and remote batches do not restart it while it is still the current file.
    video_path: Option<PathBuf>,
    /// Display size of the current video, known once mpv reports it.
    video_size: Option<(u32, u32)>,
    video_position: f64,
    video_duration: f64,
    video_overlay_second: Option<u64>,
    /// What the `--info` command printed for the current file.
    pub info_output: Option<String>,
    /// The image whose decode (and `--info` command) is still running.
    loading_path: Option<PathBuf>,
    info_tx: mpsc::Sender<InfoMessage>,
    info_rx: Receiver<InfoMessage>,
    last_video_view: Option<crate::video::view::VideoView>,
    // Dropped before the loader; WM_DESTROY also resets it before the window goes.
    video: video::VideoState,

    // Must stay last: fields drop in declaration order, and dropping the
    // loader uninitializes COM, which has to outlive every WIC object above.
    pub image_loader: ImageLoader,
}

impl AppState {
    pub fn new(options: Options) -> windows::core::Result<Self> {
        let renderer = Renderer::new()?;
        let image_loader = ImageLoader::new()?;
        let metrics = crate::metrics::PerformanceMetrics::new(options.performance_metrics)
            .map_err(|error| {
                windows::core::Error::new(E_FAIL, format!("Cannot open perf.log: {error}"))
            })?;

        let has_remote_urls = options
            .files
            .iter()
            .any(|path| crate::filelist::is_remote_url(path));
        let file_list_started = std::time::Instant::now();
        let mut filelist = if let Some(ref fl_path) = options.filelist {
            FileList::read_filelist(Path::new(fl_path)).map_err(|error| {
                windows::core::Error::new(
                    E_FAIL,
                    format!("Cannot read file list {fl_path}: {error}"),
                )
            })?
        } else if has_remote_urls || options.recursive {
            FileList::collect_local(&options.files, false)
        } else {
            FileList::collect(&options.files, options.recursive)
        };
        metrics.log(
            "file_list_collect",
            file_list_started,
            &format!("items={}", filelist.len()),
        );

        let has_recursive_directories =
            options.recursive && options.files.iter().any(|path| Path::new(path).is_dir());
        if filelist.is_empty() && !has_remote_urls && !has_recursive_directories {
            return Err(windows::core::Error::new(
                E_FAIL,
                "No image files found\nTry --help for usage information.",
            ));
        }

        // Sort
        if options.randomize {
            filelist.randomize();
        } else {
            filelist.sort_by(&options.sort, options.reverse);
        }

        // Dimension filtering
        if options.min_dimension.is_some() || options.max_dimension.is_some() {
            let min_dim = Options::parse_dimension(&options.min_dimension);
            let max_dim = Options::parse_dimension(&options.max_dimension);
            filelist.filter_dimensions(&image_loader, min_dim, max_dim);
            if filelist.is_empty() {
                return Err(windows::core::Error::new(
                    E_FAIL,
                    "No images match dimension filter",
                ));
            }
        }

        // Save filelist if requested
        if let Some(ref save_path) = options.filelist_save
            && let Err(e) = filelist.save_filelist(Path::new(save_path))
        {
            eprintln!("Failed to save filelist: {e}");
        }

        // Jump to start-at file
        if let Some(ref start) = options.start_at {
            filelist.jump_to(start);
        }

        let keybindings = keybindings::build_keymap(&options.key_binding);
        let numbered_actions = options.numbered_actions();
        let (image_load_tx, image_load_rx) = mpsc::channel();
        let (info_tx, info_rx) = mpsc::channel();
        let load_cancel = Arc::new(AtomicU64::new(0));
        let (remote_image_tx, remote_image_rx) = mpsc::channel();
        let (discovery_tx, discovery_rx) = mpsc::channel();
        let background_cancel = Arc::new(AtomicBool::new(false));

        Ok(Self {
            options,
            filelist,
            image_loader,
            renderer,
            metrics,
            current_image: None,
            animation: None,
            current_exif: None,
            hwnd: HWND::default(),
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            mode: ViewMode::Normal,
            paused: false,
            is_fullscreen: false,
            saved_rect: RECT::default(),
            drag_start: None,
            drag_pan_start: (0.0, 0.0),
            dpi_scale: 1.0,
            current_caption: None,
            keybindings,
            numbered_actions,
            thumbnail_view: None,
            image_load_tx,
            image_load_rx,
            load_cancel,
            remote_image_tx,
            remote_image_rx,
            discovery_tx,
            discovery_rx,
            scanning: false,
            next_load_id: 0,
            watcher: None,
            background_cancel,
            worker_handles: Vec::new(),
            removed_from_list: std::collections::HashSet::new(),
            window_width: DEFAULT_WIDTH,
            window_height: DEFAULT_HEIGHT,
            status_message: None,
            video_active: false,
            video_path: None,
            video_size: None,
            video_position: 0.0,
            video_duration: 0.0,
            video_overlay_second: None,
            info_output: None,
            loading_path: None,
            info_tx,
            info_rx,
            last_video_view: None,
            video: video::VideoState::Unloaded,
        })
    }
}

/// Build a FileList from options (--filelist or CLI args)
fn build_filelist(options: &Options) -> FileList {
    let mut filelist = if let Some(ref fl_path) = options.filelist {
        FileList::from_filelist(Path::new(fl_path))
    } else {
        FileList::collect(&options.files, options.recursive)
    };

    if options.randomize {
        filelist.randomize();
    } else {
        filelist.sort_by(&options.sort, options.reverse);
    }

    filelist
}

/// List mode: print file info and exit
fn run_list_mode(options: &Options) -> windows::core::Result<()> {
    let image_loader = ImageLoader::new()?;
    let mut filelist = build_filelist(options);

    let fmt = options
        .customlist
        .as_deref()
        .unwrap_or(&options.list_format);
    let total = filelist.len();

    // Populate file sizes
    for file in filelist.files_mut().iter_mut() {
        file.load_stat();
    }

    for (i, file) in filelist.files().iter().enumerate() {
        let (w, h) = match image_loader.get_dimensions(&file.path) {
            Ok((w, h)) => (Some(w), Some(h)),
            Err(_) => (None, None),
        };
        let line = expand_format(fmt, Some(file), i, total, 1.0, w, h, false);
        println!("{}", line);
    }

    Ok(())
}

/// Filter mode: print loadable or unloadable file paths and exit
fn run_filter_mode(options: &Options) -> windows::core::Result<()> {
    let image_loader = ImageLoader::new()?;
    let filelist = build_filelist(options);

    for file in filelist.files() {
        if crate::filelist::is_video_file(&file.path) {
            continue;
        }
        let loads = image_loader.load(&file.path).is_ok();
        if (options.loadable && loads) || (options.unloadable && !loads) {
            println!("{}", file.path.display());
        }
    }

    Ok(())
}

/// Multi-window mode: open a separate window for each file
pub fn run_multiwindow(options: Options) -> windows::core::Result<()> {
    window::set_dpi_awareness();

    let (init_w, init_h) = options
        .parse_geometry()
        .map(|(w, h, _, _)| (w, h))
        .unwrap_or((DEFAULT_WIDTH, DEFAULT_HEIGHT));

    let file_list_started = std::time::Instant::now();
    let local_filelist = if let Some(ref fl_path) = options.filelist {
        FileList::from_filelist(Path::new(fl_path))
    } else {
        FileList::collect_local(&options.files, options.recursive)
    };
    let initial_item_count = local_filelist.len();
    let remote_urls: Vec<String> = options
        .files
        .iter()
        .filter(|path| crate::filelist::is_remote_url(path))
        .cloned()
        .collect();
    if local_filelist.is_empty() && remote_urls.is_empty() {
        return Err(windows::core::Error::new(
            E_FAIL,
            "No image files found\nTry --help for usage information.",
        ));
    }

    // Create one AppState per window, each with a single-file filelist.
    let mut states: Vec<AppState> = Vec::new();

    let metrics =
        crate::metrics::PerformanceMetrics::new(options.performance_metrics).map_err(|error| {
            windows::core::Error::new(E_FAIL, format!("Cannot open perf.log: {error}"))
        })?;
    metrics.log(
        "file_list_collect",
        file_list_started,
        &format!("items={initial_item_count}"),
    );

    let mut window_inputs: Vec<(Option<crate::filelist::FehFile>, Option<String>)> = local_filelist
        .files()
        .iter()
        .cloned()
        .map(|file| (Some(file), None))
        .collect();
    window_inputs.extend(remote_urls.into_iter().map(|url| (None, Some(url))));

    for (file, remote_url) in window_inputs {
        let single_list = file
            .clone()
            .map(FileList::from_single)
            .unwrap_or_else(FileList::empty);
        let mut single_opts = options.clone();
        single_opts.multiwindow = false;
        single_opts.recursive = false;
        single_opts.files = file
            .as_ref()
            .map(|file| vec![file.path.to_string_lossy().into_owned()])
            .or_else(|| remote_url.clone().map(|url| vec![url]))
            .unwrap_or_default();

        let renderer = Renderer::new()?;
        let image_loader = ImageLoader::new()?;
        let state_metrics = metrics.clone();
        let keybindings = keybindings::build_keymap(&single_opts.key_binding);
        let numbered_actions = single_opts.numbered_actions();
        let (image_load_tx, image_load_rx) = mpsc::channel();
        let (info_tx, info_rx) = mpsc::channel();
        let load_cancel = Arc::new(AtomicU64::new(0));
        let (remote_image_tx, remote_image_rx) = mpsc::channel();
        let (discovery_tx, discovery_rx) = mpsc::channel();
        let background_cancel = Arc::new(AtomicBool::new(false));
        let title = file
            .as_ref()
            .map(|file| file.name.clone())
            .or_else(|| remote_url.clone())
            .unwrap_or_else(|| "fehrust".to_string());
        let hwnd = window::create_window(
            &title,
            init_w,
            init_h,
            single_opts.borderless,
            single_opts.fullscreen,
        )?;

        let mut state = AppState {
            options: single_opts,
            filelist: single_list,
            renderer,
            metrics: state_metrics,
            image_loader,
            current_image: None,
            animation: None,
            current_exif: None,
            hwnd,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            mode: ViewMode::Normal,
            paused: false,
            is_fullscreen: false,
            saved_rect: RECT::default(),
            drag_start: None,
            drag_pan_start: (0.0, 0.0),
            dpi_scale: 1.0,
            current_caption: None,
            keybindings,
            numbered_actions,
            thumbnail_view: None,
            image_load_tx,
            image_load_rx,
            load_cancel,
            remote_image_tx,
            remote_image_rx,
            discovery_tx,
            discovery_rx,
            scanning: false,
            next_load_id: 0,
            watcher: None,
            background_cancel,
            worker_handles: Vec::new(),
            removed_from_list: std::collections::HashSet::new(),
            window_width: init_w,
            window_height: init_h,
            status_message: None,
            video_active: false,
            video_path: None,
            video_size: None,
            video_position: 0.0,
            video_duration: 0.0,
            video_overlay_second: None,
            info_output: None,
            loading_path: None,
            info_tx,
            info_rx,
            last_video_view: None,
            video: video::VideoState::Unavailable(video::MULTIWINDOW_MESSAGE.to_string()),
        };

        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rect);
        }
        let cw = (rect.right - rect.left) as u32;
        let ch = (rect.bottom - rect.top) as u32;
        state.window_width = if cw > 0 { cw } else { init_w };
        state.window_height = if ch > 0 { ch } else { init_h };

        state
            .renderer
            .create_render_target(hwnd, state.window_width, state.window_height)?;
        if state.filelist.current().is_some() {
            state.load_current_image();
            if state.options.scale_down {
                state.zoom_to_fit();
            }
        }

        states.push(state);
    }

    for state in &mut states {
        window::set_app_state(state.hwnd, state as *mut AppState);
    }

    for state in &mut states {
        state.start_background_tasks(state.hwnd);
    }

    for state in &states {
        window::invalidate(state.hwnd);
    }

    window::run_message_loop();

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{copy_then_delete, move_file, slideshow_timer_ms};

    #[test]
    fn copy_then_delete_moves_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.jpg");
        let dst = dir.path().join("b.jpg");
        std::fs::write(&src, b"data").unwrap();
        copy_then_delete(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"data");
        assert!(!src.exists());
    }

    #[test]
    fn copy_then_delete_never_overwrites_existing_target() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.jpg");
        let dst = dir.path().join("b.jpg");
        std::fs::write(&src, b"new").unwrap();
        std::fs::write(&dst, b"old").unwrap();
        let err = copy_then_delete(&src, &dst).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&dst).unwrap(), b"old");
        assert_eq!(std::fs::read(&src).unwrap(), b"new");
    }

    #[test]
    fn copy_then_delete_removes_the_copy_when_source_cannot_be_deleted() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.jpg");
        let dst = dir.path().join("b.jpg");
        std::fs::write(&src, b"data").unwrap();
        // Allow reads (so the copy succeeds) but not deletion.
        let _lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&src)
            .unwrap();
        assert!(copy_then_delete(&src, &dst).is_err());
        assert!(!dst.exists(), "the copy must be rolled back");
        assert_eq!(std::fs::read(&src).unwrap(), b"data");
    }

    /// Dropping `ImageLoader` uninitializes COM, so it must be the last field
    /// of `AppState`; moving it earlier brings back the crash on exit.
    #[test]
    fn image_loader_is_the_last_app_state_field() {
        let source = include_str!("app.rs");
        let start = source.find("pub struct AppState {").unwrap();
        let body = &source[start..start + source[start..].find("\n}").unwrap()];
        let last_field = body
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty() && !l.starts_with("//"))
            .unwrap();
        assert_eq!(last_field, "pub image_loader: ImageLoader,");
    }

    #[test]
    fn move_file_never_overwrites_existing_target() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.jpg");
        let dst_dir = dir.path().join("dest");
        std::fs::create_dir(&dst_dir).unwrap();
        let dst = dst_dir.join("a.jpg");
        std::fs::write(&src, b"new").unwrap();
        std::fs::write(&dst, b"old").unwrap();

        let err = move_file(&src, &dst).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&dst).unwrap(), b"old");
        assert!(src.exists());

        std::fs::remove_file(&dst).unwrap();
        move_file(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"new");
        assert!(!src.exists());
    }

    #[test]
    fn move_file_handles_paths_over_260_characters() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("d".repeat(150)).join("e".repeat(150));
        std::fs::create_dir_all(&deep).unwrap();
        let src = deep.join("a.jpg");
        let dst = deep.join("b.jpg");
        std::fs::write(&src, b"x").unwrap();
        move_file(&src, &dst).unwrap();
        assert!(dst.exists() && !src.exists());
    }

    #[test]
    fn slideshow_timer_ms_requires_a_delay() {
        assert_eq!(slideshow_timer_ms(None), None);
    }

    #[test]
    fn slideshow_timer_ms_converts_seconds_to_milliseconds() {
        assert_eq!(slideshow_timer_ms(Some(2.5)), Some(2500));
    }

    #[test]
    fn slideshow_timer_ms_ignores_non_positive_delays() {
        assert_eq!(slideshow_timer_ms(Some(0.0)), None);
        assert_eq!(slideshow_timer_ms(Some(-1.0)), None);
    }
}

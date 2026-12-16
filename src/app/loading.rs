use super::*;

impl AppState {
    pub fn load_current_image(&mut self) {
        if let Some(file) = self.filelist.current() {
            self.metrics
                .trace("load_start", &format!("path={}", file.path.display()));
        }
        if self.scanning {
            // The first image is picked once the -r scan has found everything.
            self.show_scan_progress();
            return;
        }
        // Clear the previous file's text first: stop_video repaints at once.
        self.status_message = None;
        self.current_caption = None;
        self.info_output = None;
        self.stop_video();
        self.video_path = None;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.rotation = 0.0;
        self.flip_h = false;
        self.flip_v = false;
        self.stop_animation();
        self.renderer.clear_bitmap();
        self.current_exif = None;
        self.loading_path = None;

        if let Some(file) = self.filelist.current() {
            let exif_info = exif::read_exif(&file.path);

            // Load caption if caption_path is set
            if let Some(ref caption_path) = self.options.caption_path
                && let Some(stem) = file.path.file_stem()
            {
                let caption_file =
                    Path::new(caption_path).join(format!("{}.txt", stem.to_string_lossy()));
                if let Ok(text) = std::fs::read_to_string(&caption_file) {
                    let trimmed = text.trim().to_string();
                    if !trimmed.is_empty() {
                        self.current_caption = Some(trimmed);
                    }
                }
            }

            self.current_exif = exif_info;
            if crate::filelist::is_video_file(&file.path) {
                // Cancel any image decode still running for the previous file.
                self.next_load_id = self.next_load_id.wrapping_add(1);
                self.load_cancel.store(self.next_load_id, Ordering::Release);
                self.current_image = None;
                let path = file.path.clone();
                self.show_video(&path);
                if !self.is_showing_video() {
                    // An unplayable video is shown like a broken image: the
                    // slideshow (which an earlier image load may have
                    // stopped) moves past it.
                    self.reset_slideshow_timer(self.hwnd);
                }
                self.start_video_info();
                self.refresh_watcher();
                self.update_title();
                return;
            }
            self.next_load_id = self.next_load_id.wrapping_add(1);
            let load_id = self.next_load_id;
            self.load_cancel.store(load_id, Ordering::Release);
            let path = file.path.clone();
            let tx = self.image_load_tx.clone();
            let hwnd_raw = self.hwnd.0 as isize;
            let load_cancel = Arc::clone(&self.load_cancel);
            let background_cancel = Arc::clone(&self.background_cancel);
            let metrics = self.metrics.clone();
            let info = self.info_request();
            self.loading_path = Some(file.path.clone());
            if info.is_some() && self.hwnd != HWND::default() {
                // Hold the slideshow while the command runs; it restarts when
                // the image is shown, so a slow command never skips images.
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), SLIDESHOW_TIMER_ID);
                }
            }
            let handle = thread::spawn(move || {
                let cancelled = || {
                    background_cancel.load(Ordering::Acquire)
                        || load_cancel.load(Ordering::Acquire) != load_id
                };
                if cancelled() {
                    return;
                }
                let started = std::time::Instant::now();
                // A panic must still report back: the UI waits for this result
                // before it retries the file or restarts the slideshow.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    ImageLoader::new()
                        .and_then(|loader| loader.decode_pixels(&path, &cancelled))
                        .map_err(|error| format!("Failed to load {}: {error}", path.display()))
                }))
                .unwrap_or_else(|_| {
                    Err(format!(
                        "Failed to load {}: decoder crashed",
                        path.display()
                    ))
                });
                metrics.log("image_decode", started, &format!("path={}", path.display()));
                if cancelled() {
                    return;
                }
                // With --info the image waits for the command, so both appear together.
                let info_output = match (&info, &result) {
                    // A panic here must not stop the result being sent.
                    (Some(info), Ok(image)) => {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            info.run(image.width, image.height, &cancelled)
                        }))
                        .unwrap_or(None)
                    }
                    _ => None,
                };
                if cancelled() {
                    return;
                }
                let _ = tx.send((load_id, path, result, info_output));
                if hwnd_raw != 0 {
                    unsafe {
                        let hwnd = HWND(hwnd_raw as *mut _);
                        let _ = PostMessageW(Some(hwnd), WM_IMAGE_LOADED, WPARAM(0), LPARAM(0));
                    }
                }
            });
            self.worker_handles.push(handle);
        }

        self.refresh_watcher();
        self.update_title();
    }

    fn refresh_watcher(&mut self) {
        if !self.options.auto_reload || self.hwnd == HWND::default() {
            return;
        }
        if let Some(watcher) = self.watcher.take() {
            watcher.stop();
        }
        if let Some(parent) = self.filelist.current().and_then(|file| file.path.parent()) {
            self.watcher = Some(crate::filewatcher::start_watcher(
                parent.to_path_buf(),
                self.hwnd,
            ));
        }
    }

    pub fn process_image_loads(&mut self, hwnd: HWND) {
        while let Ok((load_id, path, result, info_output)) = self.image_load_rx.try_recv() {
            let current_path = self.filelist.current().map(|file| file.path.clone());
            if load_id != self.next_load_id || current_path.as_ref() != Some(&path) {
                continue;
            }

            self.loading_path = None;
            self.info_output = info_output;
            if self.options.info.is_some() {
                // The command may have taken seconds: count the slideshow
                // delay from when the image is shown.
                self.reset_slideshow_timer(hwnd);
            }
            match result {
                Ok(mut decoded) => {
                    let animation = decoded.animation.take();
                    let image = match self.image_loader.loaded_from_pixels(decoded) {
                        Ok(image) => image,
                        Err(error) => {
                            eprintln!("Failed to create WIC image: {error}");
                            continue;
                        }
                    };
                    if let Err(e) = self
                        .renderer
                        .load_bitmap(&image, self.image_loader.wic_factory())
                    {
                        eprintln!("Failed to create bitmap: {e}");
                    }
                    self.current_image = Some(image);
                    self.metrics
                        .trace("image_shown", &format!("path={}", path.display()));
                    self.zoom_to_fit();
                    if let Some(animation) = animation {
                        self.start_animation(animation);
                    }

                    if let Some(ref exif) = self.current_exif
                        && exif.orientation != 1
                    {
                        let (rot, fh, fv) = exif::exif_orientation_to_rotation(exif.orientation);
                        self.rotation = rot;
                        self.flip_h = fh;
                        self.flip_v = fv;
                    }
                }
                Err(error) => {
                    eprintln!("{error}");
                    self.current_image = None;
                    self.status_message = Some(error);
                }
            }
            self.update_title();
            window::invalidate(hwnd);
        }
    }

    pub fn start_background_tasks(&mut self, hwnd: HWND) {
        let urls: Vec<String> = self
            .options
            .files
            .iter()
            .filter(|path| crate::filelist::is_remote_url(path))
            .cloned()
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        if !urls.is_empty() {
            let queue = Arc::new(Mutex::new(VecDeque::from(urls)));
            let tx = self.remote_image_tx.clone();
            let hwnd_raw = hwnd.0 as isize;
            for _ in 0..4 {
                let queue = Arc::clone(&queue);
                let tx = tx.clone();
                let cancel = Arc::clone(&self.background_cancel);
                let metrics = self.metrics.clone();
                let handle = thread::spawn(move || {
                    loop {
                        if cancel.load(Ordering::Acquire) {
                            break;
                        }
                        let url = queue.lock().ok().and_then(|mut urls| urls.pop_front());
                        let Some(url) = url else {
                            break;
                        };
                        let started = std::time::Instant::now();
                        let result = crate::http::fetch_image(&url)
                            .map(crate::filelist::FehFile::new)
                            .map_err(|error| format!("Failed to fetch {url}: {error}"));
                        if cancel.load(Ordering::Acquire) {
                            break;
                        }
                        if tx.send(result).is_err() {
                            break;
                        }
                        metrics.log("remote_fetch", started, &format!("url={url}"));
                        unsafe {
                            let hwnd = HWND(hwnd_raw as *mut _);
                            let _ = PostMessageW(Some(hwnd), WM_REMOTE_IMAGE, WPARAM(0), LPARAM(0));
                        }
                    }
                });
                self.worker_handles.push(handle);
            }
        }

        if self.options.recursive && self.options.filelist.is_none() {
            self.start_recursive_discovery(hwnd);
        }
    }

    pub fn start_recursive_discovery(&mut self, hwnd: HWND) {
        let paths = self.options.files.clone();
        let tx = self.discovery_tx.clone();
        let hwnd_raw = hwnd.0 as isize;
        let cancel = Arc::clone(&self.background_cancel);
        let metrics = self.metrics.clone();
        let handle = thread::spawn(move || {
            let started = std::time::Instant::now();
            let mut item_count = 0usize;
            let post = || unsafe {
                let hwnd = HWND(hwnd_raw as *mut _);
                let _ = PostMessageW(Some(hwnd), WM_FILE_DISCOVERED, WPARAM(0), LPARAM(0));
            };
            let mut last_post = std::time::Instant::now();
            // Even if the walk panics, the UI must hear that the scan ended,
            // or it would show "Scanning..." forever.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::filelist::FileList::discover_recursive_each(&paths, &mut |file| {
                    if cancel.load(Ordering::Acquire) || tx.send(Some(file)).is_err() {
                        return false;
                    }
                    item_count += 1;
                    // Wake the UI a few times a second, not once per file.
                    if last_post.elapsed() >= std::time::Duration::from_millis(200) {
                        last_post = std::time::Instant::now();
                        post();
                    }
                    true
                });
            }));
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let _ = tx.send(None);
            post();
            metrics.log(
                "recursive_discovery_total",
                started,
                &format!("items={item_count}"),
            );
        });
        self.worker_handles.push(handle);
    }

    pub fn stop_background_tasks(&mut self) {
        self.background_cancel.store(true, Ordering::Release);
        self.load_cancel.fetch_add(1, Ordering::AcqRel);
        if let Some(watcher) = self.watcher.take() {
            watcher.stop();
        }
        for handle in self.worker_handles.drain(..) {
            let _ = handle.join();
        }
    }

    pub fn process_remote_images(&mut self, hwnd: HWND) {
        let mut added = false;
        while let Ok(result) = self.remote_image_rx.try_recv() {
            match result {
                Ok(file) => {
                    if self.accepts_dimensions(&file) {
                        self.filelist.append(file);
                        added = true;
                    }
                }
                Err(error) => eprintln!("{error}"),
            }
        }
        if added {
            self.thumbnail_view
                .as_mut()
                .map(crate::thumbnail::ThumbnailView::clear_cache);
            let current_path = self.filelist.current().map(|file| file.path.clone());
            if self.options.randomize {
                self.filelist.randomize();
            } else {
                self.filelist
                    .sort_by(&self.options.sort, self.options.reverse);
            }
            if let Some(path) = current_path {
                self.filelist.jump_to(&path.to_string_lossy());
            }
            if self.needs_reload_after_batch() {
                self.load_current_image();
            }
            self.update_title();
            window::invalidate(hwnd);
        }
    }

    pub fn process_discovered_files(&mut self, hwnd: HWND) {
        let mut added = false;
        let mut finished = false;
        let mut known: Option<std::collections::HashSet<PathBuf>> = None;
        while let Ok(message) = self.discovery_rx.try_recv() {
            let Some(file) = message else {
                finished = true;
                continue;
            };
            let known = known.get_or_insert_with(|| {
                self.filelist
                    .files()
                    .iter()
                    .map(|f| f.path.clone())
                    .collect()
            });
            if !known.contains(&file.path) && self.accepts_dimensions(&file) {
                known.insert(file.path.clone());
                self.filelist.append(file);
                added = true;
            }
        }
        if self.scanning {
            if finished {
                self.finish_scan(hwnd);
            } else if added {
                self.show_scan_progress();
                window::invalidate(hwnd);
            }
            return;
        }
        if !added {
            return;
        }
        self.thumbnail_view
            .as_mut()
            .map(crate::thumbnail::ThumbnailView::clear_cache);
        let current_path = self.filelist.current().map(|file| file.path.clone());
        if self.options.randomize {
            self.filelist.randomize();
        } else {
            self.filelist
                .sort_by(&self.options.sort, self.options.reverse);
        }
        if let Some(path) = current_path {
            self.filelist.jump_to(&path.to_string_lossy());
        }
        if self.needs_reload_after_batch() {
            self.load_current_image();
        }
        self.update_title();
        window::invalidate(hwnd);
    }

    fn show_scan_progress(&mut self) {
        self.status_message = Some(scan_progress_message(self.filelist.len()));
    }

    /// The -r scan is complete: sort or shuffle everything, show the first
    /// image and start the slideshow.
    pub(super) fn finish_scan(&mut self, hwnd: HWND) {
        self.scanning = false;
        self.status_message = None;
        if self.options.randomize {
            self.filelist.randomize();
        } else {
            self.filelist
                .sort_by(&self.options.sort, self.options.reverse);
        }
        self.filelist.set_current(0);
        if let Some(start) = self.options.start_at.clone() {
            self.filelist.jump_to(&start);
        }
        if self.filelist.is_empty() {
            self.status_message = Some("No image files found".to_string());
        } else {
            self.load_current_image();
        }
        self.reset_slideshow_timer(hwnd);
        self.update_title();
        window::invalidate(hwnd);
    }

    fn accepts_dimensions(&self, file: &crate::filelist::FehFile) -> bool {
        let min = crate::config::Options::parse_dimension(&self.options.min_dimension);
        let max = crate::config::Options::parse_dimension(&self.options.max_dimension);
        if min.is_none() && max.is_none() {
            return true;
        }
        if crate::filelist::is_video_file(&file.path) {
            return false;
        }
        match self.image_loader.get_dimensions(&file.path) {
            Ok((width, height)) => {
                min.is_none_or(|(min_w, min_h)| width >= min_w && height >= min_h)
                    && max.is_none_or(|(max_w, max_h)| width <= max_w && height <= max_h)
            }
            Err(_) => true,
        }
    }
}

fn scan_progress_message(found: usize) -> String {
    let noun = if found == 1 { "file" } else { "files" };
    format!("Scanning\u{2026} {found} {noun} found")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Options;
    use clap::Parser;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DELETE, VK_E, VK_RIGHT};

    #[test]
    fn first_image_waits_for_the_recursive_scan() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("top.png"), b"").unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let nested = dir.path().join("sub").join("nested.png");
        std::fs::write(&nested, b"").unwrap();
        let options = Options::parse_from(["fehrust", "-r", dir.path().to_str().unwrap()]);
        let mut state = AppState::new(options).unwrap();
        assert_eq!(
            state.filelist.len(),
            1,
            "only the top level is listed at start"
        );
        state.scanning = true;

        state.load_current_image();
        assert!(
            !state.is_loading_current_image(),
            "no image loads while scanning"
        );
        assert_eq!(
            state.status_message.as_deref(),
            Some("Scanning\u{2026} 1 file found")
        );

        // A batch only updates the progress.
        state
            .discovery_tx
            .send(Some(crate::filelist::FehFile::new(nested.clone())))
            .unwrap();
        state.process_discovered_files(HWND::default());
        assert!(state.scanning);
        assert_eq!(
            state.status_message.as_deref(),
            Some("Scanning\u{2026} 2 files found")
        );

        // The end of the scan (top.png found again is not duplicated) starts
        // loading the first image of the full, sorted list.
        let top = dir.path().join("top.png");
        state
            .discovery_tx
            .send(Some(crate::filelist::FehFile::new(top)))
            .unwrap();
        state.discovery_tx.send(None).unwrap();
        state.process_discovered_files(HWND::default());
        assert!(!state.scanning);
        assert_eq!(state.filelist.len(), 2);
        assert_eq!(state.filelist.current_index(), 0);
        assert!(state.is_loading_current_image());
        assert_eq!(state.status_message, None);
    }

    /// A state as `-r DIR` starts it: top level listed, scan running.
    fn scanning_state(dir: &Path, extra: &[&str]) -> AppState {
        let mut args = vec!["fehrust", "-r"];
        args.extend_from_slice(extra);
        args.push(dir.to_str().unwrap());
        let mut state = AppState::new(Options::parse_from(args)).unwrap();
        state.scanning = true;
        state
    }

    fn finish_with(state: &mut AppState, files: &[PathBuf]) {
        for file in files {
            state
                .discovery_tx
                .send(Some(crate::filelist::FehFile::new(file.clone())))
                .unwrap();
        }
        state.discovery_tx.send(None).unwrap();
        state.process_discovered_files(HWND::default());
        assert!(!state.scanning);
    }

    fn tree(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|name| {
                let path = dir.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, b"").unwrap();
                path
            })
            .collect()
    }

    #[test]
    fn scan_with_no_images_says_so() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("empty")).unwrap();
        let mut state = scanning_state(dir.path(), &[]);
        finish_with(&mut state, &[]);
        assert_eq!(
            state.status_message.as_deref(),
            Some("No image files found")
        );
    }

    #[test]
    fn scan_result_is_sorted_and_honours_start_at() {
        let dir = tempfile::tempdir().unwrap();
        let files = tree(dir.path(), &["m.png", "sub/a.png", "sub/z.png"]);
        let start = files[2].to_string_lossy().into_owned();
        let mut state = scanning_state(dir.path(), &["--sort", "name", "--start-at", &start]);
        finish_with(&mut state, &files);
        let names: Vec<_> = state
            .filelist
            .files()
            .iter()
            .map(|f| f.name.clone())
            .collect();
        assert_eq!(names, ["a.png", "m.png", "z.png"]);
        assert_eq!(state.filelist.current().unwrap().path, files[2]);
    }

    #[test]
    fn keys_and_slideshow_do_nothing_while_scanning() {
        let dir = tempfile::tempdir().unwrap();
        let files = tree(dir.path(), &["a.png", "b.png", "sub/c.png"]);
        let mut state = scanning_state(dir.path(), &["-D", "1"]);
        let before = state.filelist.current_index();
        // Delete-from-disk would recycle a file nobody can see.
        crate::input::handle_key(&mut state, HWND::default(), VK_E);
        crate::input::handle_key(&mut state, HWND::default(), VK_DELETE);
        crate::input::handle_key(&mut state, HWND::default(), VK_RIGHT);
        state.handle_timer();
        assert_eq!(state.filelist.len(), 2);
        assert_eq!(state.filelist.current_index(), before);
        assert!(files.iter().all(|f| f.exists()));
        finish_with(&mut state, &files);
        assert_eq!(state.filelist.len(), 3);
    }

    #[test]
    fn progress_message_counts_correctly() {
        assert_eq!(scan_progress_message(1), "Scanning\u{2026} 1 file found");
        assert_eq!(scan_progress_message(3), "Scanning\u{2026} 3 files found");
    }
}

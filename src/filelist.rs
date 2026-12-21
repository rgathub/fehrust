use std::path::{Path, PathBuf};

use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct FehFile {
    pub path: PathBuf,
    pub name: String,
    pub size: Option<u64>,
    pub mtime: Option<std::time::SystemTime>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl FehFile {
    pub fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self {
            path,
            name,
            size: None,
            mtime: None,
            width: None,
            height: None,
        }
    }

    /// Populate size/mtime from filesystem metadata
    pub fn load_stat(&mut self) {
        if let Ok(meta) = std::fs::metadata(&self.path) {
            self.size = Some(meta.len());
            self.mtime = meta.modified().ok();
        }
    }
}

#[derive(Debug)]
pub struct FileList {
    files: Vec<FehFile>,
    current: usize,
}

const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "bmp", "gif", "tiff", "tif", "webp", "ico", "svg", "heif", "heic",
    "avif", "jxl", "raw", "cr2", "nef", "arw", "dng",
];

fn is_image_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMAGE_EXTENSIONS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts", "3gp",
];

pub fn is_video_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| VIDEO_EXTENSIONS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// Files the list accepts: images and videos.
fn is_listable_file(path: &Path) -> bool {
    is_image_file(path) || is_video_file(path)
}

/// Small non-cryptographic xorshift generator for shuffling.
struct Shuffler(u64);

impl Shuffler {
    fn new() -> Self {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        std::time::SystemTime::now().hash(&mut h);
        std::process::id().hash(&mut h);
        Self(h.finish() | 1)
    }

    /// A number in `0..n` (`n` > 0).
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 as usize) % n
    }
}

/// Decodes list-file bytes: UTF-8 (a leading BOM is dropped) or UTF-16 LE/BE
/// with a BOM.
fn decode_list_text(bytes: &[u8]) -> Option<String> {
    let utf16 = |be: bool| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| {
                if be {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                }
            })
            .collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xFF, 0xFE, ..] => utf16(false),
        [0xFE, 0xFF, ..] => utf16(true),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
}

/// The file a list line names: the line as written when that file exists
/// (names may start or end with spaces), otherwise the line trimmed.
fn list_entry_path(line: &str) -> Option<PathBuf> {
    let line = line.trim_end_matches('\r');
    if line.trim().is_empty() {
        return None;
    }
    let exact = PathBuf::from(line);
    if exact.is_file() {
        return Some(exact);
    }
    let trimmed = PathBuf::from(line.trim());
    trimmed.is_file().then_some(trimmed)
}

impl FileList {
    pub fn empty() -> Self {
        Self {
            files: Vec::new(),
            current: 0,
        }
    }

    /// Create a FileList from a single file
    pub fn from_single(file: FehFile) -> Self {
        Self {
            files: vec![file],
            current: 0,
        }
    }

    /// Collect files from a list of paths (files and/or directories)
    pub fn collect(paths: &[String], recursive: bool) -> Self {
        let mut list = Self::collect_local(paths, recursive);

        for path_str in paths {
            if !is_remote_url(path_str) {
                continue;
            }
            match crate::http::fetch_image(path_str) {
                Ok(local_path) if is_listable_file(&local_path) => {
                    list.files.push(FehFile::new(local_path));
                }
                Ok(_) => {}
                Err(e) => eprintln!("Failed to fetch {}: {}", path_str, e),
            }
        }

        list
    }

    /// Collect local files without performing network I/O.
    pub fn collect_local(paths: &[String], recursive: bool) -> Self {
        let mut files = Vec::new();

        for path_str in paths {
            if is_remote_url(path_str) {
                continue;
            }

            let path = PathBuf::from(path_str);
            if path.is_file() {
                if is_listable_file(&path) {
                    files.push(FehFile::new(path));
                }
            } else if path.is_dir() {
                if recursive {
                    for entry in WalkDir::new(&path)
                        .follow_links(true)
                        .into_iter()
                        .filter_map(|e| e.ok())
                    {
                        if entry.file_type().is_file() && is_listable_file(entry.path()) {
                            files.push(FehFile::new(entry.into_path()));
                        }
                    }
                } else {
                    if let Ok(entries) = std::fs::read_dir(&path) {
                        for entry in entries.filter_map(|e| e.ok()) {
                            let p = entry.path();
                            if p.is_file() && is_listable_file(&p) {
                                files.push(FehFile::new(p));
                            }
                        }
                    }
                }
            }
        }

        Self { files, current: 0 }
    }

    pub fn append(&mut self, file: FehFile) {
        self.files.push(file);
    }

    /// Discover image files under directories without following symlinks.
    #[cfg(test)]
    pub fn discover_recursive(paths: &[String]) -> Vec<FehFile> {
        let mut files = Vec::new();
        Self::discover_recursive_each(paths, &mut |file| {
            files.push(file);
            true
        });
        files
    }

    /// Like [`discover_recursive`](Self::discover_recursive), but hands each
    /// file over as soon as it is found. Stops when `found` returns false.
    pub fn discover_recursive_each(paths: &[String], found: &mut dyn FnMut(FehFile) -> bool) {
        for path_str in paths {
            if is_remote_url(path_str) {
                continue;
            }
            let path = PathBuf::from(path_str);
            if !path.is_dir() {
                continue;
            }
            for entry in WalkDir::new(path)
                .follow_links(false)
                .into_iter()
                .filter_map(|entry| entry.ok())
            {
                if entry.file_type().is_file()
                    && is_listable_file(entry.path())
                    && !found(FehFile::new(entry.into_path()))
                {
                    return;
                }
            }
        }
    }

    pub fn sort_by(&mut self, mode: &str, reverse: bool) {
        match mode {
            "name" => self
                .files
                .sort_by(|a, b| natord::compare(&a.name.to_lowercase(), &b.name.to_lowercase())),
            "filename" => self.files.sort_by(|a, b| {
                natord::compare(
                    &a.path.to_string_lossy().to_lowercase(),
                    &b.path.to_string_lossy().to_lowercase(),
                )
            }),
            "dirname" => self.files.sort_by(|a, b| {
                let da = a.path.parent().map(|p| p.to_string_lossy().to_lowercase());
                let db = b.path.parent().map(|p| p.to_string_lossy().to_lowercase());
                da.cmp(&db)
                    .then_with(|| natord::compare(&a.name.to_lowercase(), &b.name.to_lowercase()))
            }),
            "mtime" => {
                for f in &mut self.files {
                    f.load_stat();
                }

                self.files.sort_by_key(|a| a.mtime);
            }
            "size" => {
                for f in &mut self.files {
                    f.load_stat();
                }
                self.files.sort_by_key(|a| a.size);
            }
            "width" | "height" | "pixels" => {
                let loader = crate::image_loader::ImageLoader::new();
                if let Ok(loader) = loader {
                    for f in &mut self.files {
                        if f.width.is_none()
                            && let Ok((w, h)) = loader.get_dimensions(&f.path)
                        {
                            f.width = Some(w);
                            f.height = Some(h);
                        }
                    }
                }
                match mode {
                    "width" => self.files.sort_by_key(|f| f.width.unwrap_or(0)),
                    "height" => self.files.sort_by_key(|f| f.height.unwrap_or(0)),
                    "pixels" => self.files.sort_by_key(|f| {
                        (f.width.unwrap_or(0) as u64) * (f.height.unwrap_or(0) as u64)
                    }),
                    _ => unreachable!(),
                }
            }
            "format" => self.files.sort_by(|a, b| {
                let ext_a = a
                    .path
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let ext_b = b
                    .path
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                ext_a
                    .cmp(&ext_b)
                    .then_with(|| natord::compare(&a.name.to_lowercase(), &b.name.to_lowercase()))
            }),
            "none" => {}
            _ => self
                .files
                .sort_by(|a, b| natord::compare(&a.name.to_lowercase(), &b.name.to_lowercase())),
        }

        if reverse {
            self.files.reverse();
        }
    }

    pub fn randomize(&mut self) {
        let mut rng = Shuffler::new();
        // Fisher-Yates shuffle
        let n = self.files.len();
        for i in (1..n).rev() {
            let j = rng.below(i + 1);
            self.files.swap(i, j);
        }
    }

    /// Inserts `new_files` at random places after the current file, so
    /// files already in the list keep their order and the current file stays
    /// selected; every new file is still ahead of the viewer.
    pub fn insert_shuffled(&mut self, new_files: Vec<FehFile>) {
        let mut rng = Shuffler::new();
        let first_slot = if self.files.is_empty() {
            0
        } else {
            self.current + 1
        };
        for file in new_files {
            let index = first_slot + rng.below(self.files.len() - first_slot + 1);
            self.files.insert(index, file);
        }
    }

    /// Move to file matching start_at, if found
    pub fn jump_to(&mut self, start_at: &str) {
        let target = Path::new(start_at);
        // Try exact match first
        if let Some(idx) = self.files.iter().position(|f| f.path == target) {
            self.current = idx;
            return;
        }
        // Try basename match
        let target_name = target
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase());
        if let Some(name) = target_name
            && let Some(idx) = self
                .files
                .iter()
                .position(|f| f.name.to_lowercase() == name)
        {
            self.current = idx;
        }
    }

    pub fn current(&self) -> Option<&FehFile> {
        self.files.get(self.current)
    }

    pub fn current_index(&self) -> usize {
        self.current
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn file_at(&self, index: usize) -> Option<&FehFile> {
        self.files.get(index)
    }

    pub fn set_current(&mut self, index: usize) {
        if index < self.files.len() {
            self.current = index;
        }
    }

    pub fn next(&mut self) -> bool {
        if self.files.is_empty() {
            return false;
        }
        if self.current + 1 < self.files.len() {
            self.current += 1;
            true
        } else {
            self.current = 0;
            true
        }
    }

    pub fn prev(&mut self) -> bool {
        if self.files.is_empty() {
            return false;
        }
        if self.current > 0 {
            self.current -= 1;
        } else {
            self.current = self.files.len() - 1;
        }
        true
    }

    pub fn jump_first(&mut self) {
        self.current = 0;
    }

    pub fn jump_last(&mut self) {
        if !self.files.is_empty() {
            self.current = self.files.len() - 1;
        }
    }

    pub fn jump_forward(&mut self, n: usize) {
        if self.files.is_empty() {
            return;
        }
        self.current = (self.current + n) % self.files.len();
    }

    pub fn jump_back(&mut self, n: usize) {
        if self.files.is_empty() {
            return;
        }
        let len = self.files.len();
        self.current = (self.current + len - (n % len)) % len;
    }

    pub fn remove_current(&mut self) -> bool {
        if self.files.is_empty() {
            return false;
        }
        self.files.remove(self.current);
        if self.current >= self.files.len() && !self.files.is_empty() {
            self.current = self.files.len() - 1;
        }
        !self.files.is_empty()
    }

    /// Remove the entry for `path`, keeping the current image selected when a
    /// different one is removed. Returns false if the list is now empty.
    pub fn remove_path(&mut self, path: &Path) -> bool {
        if self.current().is_some_and(|file| file.path == path) {
            return self.remove_current();
        }
        if let Some(index) = self.files.iter().position(|file| file.path == path) {
            self.files.remove(index);
            if index < self.current {
                self.current -= 1;
            }
        }
        !self.files.is_empty()
    }

    /// Drop local entries whose file no longer exists, keeping the current
    /// image selected. Returns false when the current image itself is gone
    /// (or the list was empty), so the caller must show what is now current.
    pub fn retain_existing(&mut self) -> bool {
        let current = self.current().map(|file| file.path.clone());
        let before = self.current;
        self.files
            .retain(|file| is_remote_url(&file.path.to_string_lossy()) || file.path.exists());
        if let Some(path) = current
            && let Some(index) = self.files.iter().position(|file| file.path == path)
        {
            self.current = index;
            return true;
        }
        self.current = before.min(self.files.len().saturating_sub(1));
        false
    }

    /// Get a shared reference to the file list
    pub fn files(&self) -> &[FehFile] {
        &self.files
    }

    /// Get a mutable reference to the file list
    pub fn files_mut(&mut self) -> &mut Vec<FehFile> {
        &mut self.files
    }

    /// Load file paths from a text file (one per line), keeping only image files
    /// Reads a list file (one path per line). Accepts UTF-8, with or
    /// without a byte-order mark, and UTF-16 with a byte-order mark (what
    /// Windows PowerShell 5 writes with `>`).
    pub fn read_filelist(path: &Path) -> std::io::Result<Self> {
        let bytes = std::fs::read(path)?;
        let content = decode_list_text(&bytes).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "not UTF-8 or UTF-16 text")
        })?;
        let files: Vec<FehFile> = content
            .lines()
            .filter_map(list_entry_path)
            .filter(|p| is_listable_file(p))
            .map(FehFile::new)
            .collect();
        Ok(Self { files, current: 0 })
    }

    /// Like [`Self::read_filelist`], but reports a read error on stderr and
    /// gives an empty list.
    pub fn from_filelist(path: &Path) -> Self {
        Self::read_filelist(path).unwrap_or_else(|error| {
            eprintln!("Cannot read file list {}: {error}", path.display());
            Self::empty()
        })
    }

    /// Save file paths to a text file (one per line). Writes a temporary
    /// file and renames it over `path`, so a failed save leaves the old
    /// list intact. Paths that are not valid Unicode cannot be written as
    /// text and are skipped with a warning.
    pub fn save_filelist(&self, path: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let mut text = String::new();
        for file in &self.files {
            match file.path.to_str() {
                Some(line) => {
                    text.push_str(line);
                    text.push('\n');
                }
                None => eprintln!(
                    "Not saved to the file list (name is not valid Unicode): {}",
                    file.path.display()
                ),
            }
        }
        let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
        tmp_name.push(".tmp");
        let tmp_path = path.with_file_name(tmp_name);
        let result = (|| {
            let mut f = std::fs::File::create(&tmp_path)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp_path, path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
        result
    }

    /// Filter files by image dimensions
    pub fn filter_dimensions(
        &mut self,
        loader: &crate::image_loader::ImageLoader,
        min: Option<(u32, u32)>,
        max: Option<(u32, u32)>,
    ) {
        self.files.retain(|f| {
            if is_video_file(&f.path) {
                return false;
            }
            match loader.get_dimensions(&f.path) {
                Ok((w, h)) => {
                    if let Some((min_w, min_h)) = min
                        && (w < min_w || h < min_h)
                    {
                        return false;
                    }
                    if let Some((max_w, max_h)) = max
                        && (w > max_w || h > max_h)
                    {
                        return false;
                    }
                    true
                }
                Err(_) => true, // keep files we can't read
            }
        });
        if self.current >= self.files.len() && !self.files.is_empty() {
            self.current = self.files.len() - 1;
        } else if self.files.is_empty() {
            self.current = 0;
        }
    }
}

pub fn is_remote_url(path: &str) -> bool {
    path.starts_with("http://") || path.starts_with("https://")
}

#[cfg(test)]
#[path = "filelist_tests.rs"]
mod tests;

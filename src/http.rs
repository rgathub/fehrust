use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum download size (512 MB)
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// Maximum total cache size (1 GB)
const MAX_CACHE_BYTES: u64 = 1024 * 1024 * 1024;

/// Content-Type prefixes accepted as images
const IMAGE_CONTENT_TYPES: &[&str] = &[
    "image/",
    "application/octet-stream", // some servers serve images as binary
];

/// Download an image from a URL and cache it locally.
/// Returns the path to the cached file.
pub fn fetch_image(url: &str) -> Result<PathBuf, String> {
    let cache_dir = std::env::temp_dir().join("fehrust");
    fs::create_dir_all(&cache_dir).map_err(|e| format!("Cannot create cache dir: {e}"))?;

    // Build a safe filename from the URL
    let filename = url_to_filename(url);
    let cached_path = cache_dir.join(&filename);

    // Return cached copy if it exists
    if cached_path.exists() {
        return Ok(cached_path);
    }

    // Evict old cache entries before downloading
    evict_cache(&cache_dir);

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .build()
        .into();
    let response = agent
        .get(url)
        .call()
        .map_err(|e| format!("HTTP request failed: {e}"))?;

    // Validate Content-Type
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    if !IMAGE_CONTENT_TYPES
        .iter()
        .any(|ct| content_type.starts_with(ct))
    {
        return Err(format!(
            "Response Content-Type '{content_type}' is not an image type"
        ));
    }

    let mut body = Vec::new();
    response
        .into_parts()
        .1
        .into_reader()
        .take(MAX_DOWNLOAD_BYTES)
        .read_to_end(&mut body)
        .map_err(|e| format!("Failed to read response body: {e}"))?;

    if body.len() as u64 >= MAX_DOWNLOAD_BYTES {
        return Err(format!(
            "Download exceeds maximum size of {} MB",
            MAX_DOWNLOAD_BYTES / (1024 * 1024)
        ));
    }

    let temp_path = cache_dir.join(format!(
        ".{filename}.{}.tmp",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("Invalid system time: {e}"))?
            .as_nanos()
    ));
    let mut file =
        fs::File::create(&temp_path).map_err(|e| format!("Cannot create cache file: {e}"))?;
    file.write_all(&body)
        .map_err(|e| format!("Cannot write cache file: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("Cannot flush cache file: {e}"))?;
    fs::rename(&temp_path, &cached_path).map_err(|e| format!("Cannot publish cache file: {e}"))?;

    Ok(cached_path)
}

/// Evict oldest cache entries when total size exceeds the limit.
fn evict_cache(cache_dir: &std::path::Path) {
    evict_cache_to(cache_dir, MAX_CACHE_BYTES);
}

/// Delete the oldest files in `cache_dir` until it holds at most `max_bytes`.
fn evict_cache_to(cache_dir: &std::path::Path, max_bytes: u64) {
    let entries: Vec<_> = match fs::read_dir(cache_dir) {
        Ok(rd) => rd.filter_map(|e| e.ok()).collect(),
        Err(_) => return,
    };

    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = entries
        .iter()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            Some((e.path(), meta.len(), mtime))
        })
        .collect();

    let total_size: u64 = files.iter().map(|(_, size, _)| size).sum();
    if total_size <= max_bytes {
        return;
    }

    // Sort oldest first
    files.sort_by_key(|(_, _, mtime)| *mtime);

    let mut freed = 0u64;
    let to_free = total_size - max_bytes;
    for (path, size, _) in &files {
        if freed >= to_free {
            break;
        }
        if fs::remove_file(path).is_ok() {
            freed += size;
        }
    }
}

/// Convert a URL to a safe local filename, preserving the extension.
fn url_to_filename(url: &str) -> String {
    // FNV-1a: stable across Rust versions, unlike DefaultHasher, so cached
    // files keep their names after a toolchain upgrade.
    let hash = url.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });

    // Try to extract file extension from the URL's path: drop the query
    // and the #fragment first (videos are told apart by their extension).
    let path_part = url.split(['?', '#']).next().unwrap_or(url);
    let ext = path_part
        .rsplit('/')
        .next()
        .and_then(|segment| {
            let dot_pos = segment.rfind('.')?;
            let ext = &segment[dot_pos + 1..];
            if ext.len() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
                Some(ext.to_lowercase())
            } else {
                None
            }
        })
        .unwrap_or_else(|| "jpg".to_string());

    format!("{hash:016x}.{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_to_filename_jpg() {
        let name = url_to_filename("http://example.com/photo.jpg");
        assert!(name.ends_with(".jpg"));
    }

    #[test]
    fn url_to_filename_png_lowercase() {
        let name = url_to_filename("http://example.com/photo.PNG");
        assert!(name.ends_with(".png"));
    }

    #[test]
    fn url_to_filename_no_ext() {
        let name = url_to_filename("http://example.com/data");
        assert!(name.ends_with(".jpg"));
    }

    #[test]
    fn url_to_filename_deterministic() {
        let a = url_to_filename("http://example.com/photo.jpg");
        let b = url_to_filename("http://example.com/photo.jpg");
        assert_eq!(a, b);
    }

    #[test]
    fn url_to_filename_is_stable_across_builds() {
        assert_eq!(
            url_to_filename("http://example.com/photo.jpg"),
            "a6947db175ca3302.jpg"
        );
    }

    #[test]
    fn url_to_filename_different() {
        let a = url_to_filename("http://example.com/a.jpg");
        let b = url_to_filename("http://example.com/b.jpg");
        assert_ne!(a, b);
    }

    #[test]
    fn url_to_filename_ignores_query_string() {
        assert!(url_to_filename("https://example.com/photo.JPEG?size=large").ends_with(".jpeg"));
    }

    #[test]
    fn url_to_filename_ignores_fragment() {
        assert!(url_to_filename("https://example.com/clip.mp4#t=5").ends_with(".mp4"));
        assert!(url_to_filename("https://example.com/a.png?x=1#v2").ends_with(".png"));
        assert!(url_to_filename("https://example.com/data#frag.png").ends_with(".jpg"));
    }

    #[test]
    fn url_to_filename_rejects_invalid_extensions() {
        assert!(url_to_filename("https://example.com/photo.verylongextension").ends_with(".jpg"));
        assert!(url_to_filename("https://example.com/photo.bad-ext").ends_with(".jpg"));
    }

    #[test]
    fn evict_cache_ignores_missing_directory_and_subdirectories() {
        let temp = tempfile::tempdir().unwrap();
        let nested = temp.path().join("nested");
        std::fs::create_dir(&nested).unwrap();
        evict_cache(temp.path());
        evict_cache(&temp.path().join("missing"));
        assert!(nested.is_dir());
    }

    #[test]
    fn evict_cache_removes_oldest_files_first() {
        use std::time::{Duration, SystemTime};
        let temp = tempfile::tempdir().unwrap();
        let base = SystemTime::now() - Duration::from_secs(3600);
        let names = ["oldest.jpg", "old.jpg", "new.jpg", "newest.jpg"];
        for (i, name) in names.iter().enumerate() {
            let path = temp.path().join(name);
            std::fs::write(&path, [0u8; 100]).unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(base + Duration::from_secs(60 * i as u64))
                .unwrap();
        }

        // 400 bytes held, 250 allowed: the two oldest go.
        evict_cache_to(temp.path(), 250);
        let exists = |name: &str| temp.path().join(name).exists();
        assert!(!exists("oldest.jpg"));
        assert!(!exists("old.jpg"));
        assert!(exists("new.jpg"));
        assert!(exists("newest.jpg"));

        // Under the limit: nothing more is removed.
        evict_cache_to(temp.path(), 250);
        assert!(exists("new.jpg"));
        assert!(exists("newest.jpg"));
    }

    #[test]
    fn evict_cache_keeps_files_at_exactly_the_limit() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("a.jpg"), [0u8; 100]).unwrap();
        std::fs::write(temp.path().join("b.jpg"), [0u8; 100]).unwrap();
        evict_cache_to(temp.path(), 200);
        assert!(temp.path().join("a.jpg").exists());
        assert!(temp.path().join("b.jpg").exists());
    }
}

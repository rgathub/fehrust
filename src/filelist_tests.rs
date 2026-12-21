use super::*;
use std::path::{Path, PathBuf};

fn make_list(names: &[&str]) -> FileList {
    let files: Vec<FehFile> = names
        .iter()
        .map(|n| FehFile::new(PathBuf::from(n)))
        .collect();
    let mut list = FileList::from_single(files[0].clone());
    *list.files_mut() = files;
    list
}

fn make_empty_list() -> FileList {
    let mut list = FileList::from_single(FehFile::new(PathBuf::from("dummy.jpg")));
    list.remove_current();
    list
}

// ── Navigation ──────────────────────────────────────────────

#[test]
fn from_single() {
    let f = FehFile::new(PathBuf::from("photo.jpg"));
    let list = FileList::from_single(f);
    assert_eq!(list.len(), 1);
    assert!(list.current().is_some());
    assert_eq!(list.current().unwrap().name, "photo.jpg");
}

#[test]
fn current_empty() {
    let list = make_empty_list();
    assert!(list.current().is_none());
    assert!(list.is_empty());
}

#[test]
fn next_advances() {
    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(list.current_index(), 0);
    assert!(list.next());
    assert_eq!(list.current_index(), 1);
}

#[test]
fn next_wraps() {
    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg"]);
    list.next();
    list.next();
    assert_eq!(list.current_index(), 2);
    list.next();
    assert_eq!(list.current_index(), 0);
}

#[test]
fn prev_wraps() {
    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(list.current_index(), 0);
    assert!(list.prev());
    assert_eq!(list.current_index(), 2);
}

#[test]
fn prev_decrements() {
    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg"]);
    list.set_current(2);
    assert!(list.prev());
    assert_eq!(list.current_index(), 1);
}

#[test]
fn next_empty() {
    let mut list = make_empty_list();
    assert!(!list.next());
}

#[test]
fn prev_empty() {
    let mut list = make_empty_list();
    assert!(!list.prev());
}

#[test]
fn jump_first() {
    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg"]);
    list.set_current(5);
    assert_eq!(list.current_index(), 5);
    list.jump_first();
    assert_eq!(list.current_index(), 0);
}

#[test]
fn jump_last() {
    let names: Vec<String> = (0..10).map(|i| format!("img{}.jpg", i)).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let mut list = make_list(&refs);
    list.jump_last();
    assert_eq!(list.current_index(), 9);
}

#[test]
fn jump_forward() {
    let names: Vec<String> = (0..10).map(|i| format!("img{}.jpg", i)).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let mut list = make_list(&refs);
    list.jump_forward(3);
    assert_eq!(list.current_index(), 3);
}

#[test]
fn jump_forward_wraps() {
    let names: Vec<String> = (0..10).map(|i| format!("img{}.jpg", i)).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let mut list = make_list(&refs);
    list.set_current(8);
    list.jump_forward(5);
    assert_eq!(list.current_index(), 3);
}

#[test]
fn jump_back() {
    let names: Vec<String> = (0..10).map(|i| format!("img{}.jpg", i)).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let mut list = make_list(&refs);
    list.set_current(5);
    list.jump_back(3);
    assert_eq!(list.current_index(), 2);
}

#[test]
fn jump_back_wraps() {
    let names: Vec<String> = (0..10).map(|i| format!("img{}.jpg", i)).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let mut list = make_list(&refs);
    list.set_current(1);
    list.jump_back(3);
    assert_eq!(list.current_index(), 8);
}

#[test]
fn set_current_valid() {
    let names: Vec<String> = (0..10).map(|i| format!("img{}.jpg", i)).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let mut list = make_list(&refs);
    list.set_current(5);
    assert_eq!(list.current_index(), 5);
}

#[test]
fn set_current_oob() {
    let names: Vec<String> = (0..10).map(|i| format!("img{}.jpg", i)).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let mut list = make_list(&refs);
    list.set_current(20);
    assert_eq!(list.current_index(), 0);
}

// ── Removal ─────────────────────────────────────────────────

#[test]
fn remove_current_middle() {
    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg"]);
    list.set_current(1);
    assert!(list.remove_current());
    assert_eq!(list.len(), 2);
    assert!(list.current().is_some());
}

#[test]
fn remove_last_item() {
    let mut list = make_list(&["only.jpg"]);
    assert!(!list.remove_current());
    assert!(list.is_empty());
}

#[test]
fn remove_at_end() {
    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg"]);
    list.set_current(2);
    assert!(list.remove_current());
    assert_eq!(list.len(), 2);
    assert_eq!(list.current_index(), 1);
}

// ── Sorting ─────────────────────────────────────────────────

#[test]
fn sort_name_natural() {
    let mut list = make_list(&["img2.jpg", "img10.jpg", "img1.jpg"]);
    list.sort_by("name", false);
    let names: Vec<&str> = list.files().iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, vec!["img1.jpg", "img2.jpg", "img10.jpg"]);
}

#[test]
fn sort_reverse() {
    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg"]);
    list.sort_by("name", true);
    let names: Vec<&str> = list.files().iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, vec!["c.jpg", "b.jpg", "a.jpg"]);
}

#[test]
fn sort_none_preserves_order() {
    let mut list = make_list(&["z.jpg", "a.jpg", "m.jpg"]);
    list.sort_by("none", false);
    let names: Vec<&str> = list.files().iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, vec!["z.jpg", "a.jpg", "m.jpg"]);
}

#[test]
fn sort_format() {
    let mut list = make_list(&["b.png", "a.jpg", "c.png", "d.jpg"]);
    list.sort_by("format", false);
    let exts: Vec<String> = list
        .files()
        .iter()
        .map(|f| f.path.extension().unwrap().to_string_lossy().to_lowercase())
        .collect();
    assert_eq!(exts, vec!["jpg", "jpg", "png", "png"]);
}

// ── is_image_file ───────────────────────────────────────────

#[test]
fn is_image_jpg() {
    assert!(is_image_file(Path::new("photo.jpg")));
}

#[test]
fn is_image_png_upper() {
    assert!(is_image_file(Path::new("photo.PNG")));
}

#[test]
fn is_image_txt() {
    assert!(!is_image_file(Path::new("readme.txt")));
}

#[test]
fn is_image_no_ext() {
    assert!(!is_image_file(Path::new("binary")));
}

#[test]
fn is_video_mp4_and_upper_mkv() {
    assert!(is_video_file(Path::new("a.mp4")));
    assert!(is_video_file(Path::new("B.MKV")));
    assert!(!is_video_file(Path::new("a.jpg")));
}

#[test]
fn collect_includes_videos() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.jpg"), b"fixture").unwrap();
    std::fs::write(dir.path().join("b.mp4"), b"fixture").unwrap();
    std::fs::write(dir.path().join("c.txt"), b"fixture").unwrap();
    let list = FileList::collect(&[dir.path().to_string_lossy().into_owned()], false);
    assert_eq!(list.len(), 2);
}

#[test]
fn filter_dimensions_skips_videos_without_probing() {
    let loader = crate::image_loader::ImageLoader::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("b.mp4");
    std::fs::write(&video, b"not decodable").unwrap();
    let mut list = FileList::from_single(FehFile::new(video));

    list.filter_dimensions(&loader, Some((1, 1)), None);
    assert_eq!(list.len(), 0);
}

#[test]
fn remote_url_detection_is_scheme_specific() {
    assert!(is_remote_url("http://example.com/image.png"));
    assert!(is_remote_url("https://example.com/image.png"));
    assert!(!is_remote_url("ftp://example.com/image.png"));
    assert!(!is_remote_url("C:\\images\\image.png"));
}

#[test]
fn collect_local_ignores_remote_urls() {
    let dir = tempfile::tempdir().unwrap();
    let image_path = dir.path().join("local.png");
    std::fs::write(&image_path, b"fixture").unwrap();
    let list = FileList::collect_local(
        &[
            image_path.to_string_lossy().into_owned(),
            "https://example.com/remote.png".to_string(),
        ],
        false,
    );
    assert_eq!(list.len(), 1);
    assert_eq!(list.current().unwrap().path, image_path);
}

#[test]
fn recursive_discovery_finds_nested_images_without_following_links() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    let image_path = nested.join("nested.png");
    std::fs::write(&image_path, b"fixture").unwrap();

    let paths = vec![dir.path().to_string_lossy().into_owned()];
    let files = FileList::discover_recursive(&paths);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, image_path);
}

#[test]
fn filelist_round_trip_ignores_missing_and_non_image_paths() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("image.png");
    let text = dir.path().join("notes.txt");
    let list_file = dir.path().join("files.txt");
    std::fs::write(&image, b"fixture").unwrap();
    std::fs::write(&text, b"not an image").unwrap();
    std::fs::write(
        &list_file,
        format!(
            "{}\n\n{}\n{}\n",
            image.display(),
            text.display(),
            dir.path().join("missing.jpg").display()
        ),
    )
    .unwrap();

    let list = FileList::from_filelist(&list_file);
    assert_eq!(list.len(), 1);
    assert_eq!(list.current().unwrap().path, image);
}

#[test]
fn save_filelist_reports_parent_directory_errors() {
    let list = make_list(&["image.png"]);
    let result = list.save_filelist(Path::new("tests/does-not-exist/files.txt"));
    assert!(result.is_err());
}

#[test]
fn filter_dimensions_applies_minimum_and_maximum_bounds() {
    let loader = crate::image_loader::ImageLoader::new().unwrap();
    let mut list =
        FileList::from_single(FehFile::new(PathBuf::from("tests/fixtures/test_1x1.png")));
    list.append(FehFile::new(PathBuf::from("tests/fixtures/missing.png")));

    list.filter_dimensions(&loader, Some((1, 1)), Some((1, 1)));
    assert_eq!(list.len(), 2);

    list.filter_dimensions(&loader, Some((2, 2)), None);
    assert_eq!(list.len(), 1);
    assert_eq!(
        list.current().unwrap().path,
        PathBuf::from("tests/fixtures/missing.png")
    );
}

// ── File I/O ────────────────────────────────────────────────

#[test]
fn save_and_load_filelist() {
    use std::io::Write;

    let dir = tempfile::tempdir().unwrap();
    let img_names = ["one.jpg", "two.png", "three.gif"];
    let mut paths = Vec::new();
    for name in &img_names {
        let p = dir.path().join(name);
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(b"fake").unwrap();
        paths.push(p);
    }

    let files: Vec<FehFile> = paths.iter().map(|p| FehFile::new(p.clone())).collect();
    let mut list = FileList::from_single(files[0].clone());
    *list.files_mut() = files;

    let list_path = dir.path().join("filelist.txt");
    list.save_filelist(&list_path).unwrap();

    let loaded = FileList::from_filelist(&list_path);
    assert_eq!(loaded.len(), 3);
    let loaded_names: Vec<&str> = loaded.files().iter().map(|f| f.name.as_str()).collect();
    for name in &img_names {
        assert!(loaded_names.contains(name));
    }
}

#[test]
fn jump_to_match() {
    let mut list = make_list(&["alpha.jpg", "beta.jpg", "gamma.jpg"]);
    list.jump_to("beta.jpg");
    assert_eq!(list.current_index(), 1);
}

// ── Misc ────────────────────────────────────────────────────

#[test]
fn randomize_preserves_length() {
    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]);
    list.randomize();
    assert_eq!(list.len(), 5);
    let mut names: Vec<String> = list.files().iter().map(|f| f.name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]);
}

#[test]
fn remove_path_keeps_a_different_current_image_selected() {
    let mut list = FileList::empty();
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        list.append(FehFile::new(PathBuf::from(name)));
    }
    let current = |list: &FileList| list.current().unwrap().path.clone();

    list.set_current(1);
    assert!(list.remove_path(Path::new("a.jpg")));
    assert_eq!(current(&list), Path::new("b.jpg"));
    assert!(list.remove_path(Path::new("missing.jpg")));
    assert_eq!(list.len(), 2);
    assert!(list.remove_path(Path::new("b.jpg")));
    assert_eq!(current(&list), Path::new("c.jpg"));
    assert!(!list.remove_path(Path::new("c.jpg")));
}

fn names(list: &FileList) -> Vec<&str> {
    list.files().iter().map(|f| f.name.as_str()).collect()
}

fn with_dims(list: &mut FileList, dims: &[Option<(u32, u32)>]) {
    for (file, d) in list.files_mut().iter_mut().zip(dims) {
        file.width = d.map(|(w, _)| w);
        file.height = d.map(|(_, h)| h);
    }
}

#[test]
fn sort_by_width_height_and_pixels() {
    // Paths don't exist, so missing dimensions stay unknown and sort as 0.
    let dims = [Some((300, 100)), Some((100, 400)), None, Some((200, 200))];
    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    with_dims(&mut list, &dims);
    list.sort_by("width", false);
    assert_eq!(names(&list), ["c.jpg", "b.jpg", "d.jpg", "a.jpg"]);

    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    with_dims(&mut list, &dims);
    list.sort_by("height", false);
    assert_eq!(names(&list), ["c.jpg", "a.jpg", "d.jpg", "b.jpg"]);

    let mut list = make_list(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    with_dims(&mut list, &dims);
    list.sort_by("pixels", true);
    assert_eq!(names(&list), ["d.jpg", "b.jpg", "a.jpg", "c.jpg"]);
}

#[test]
fn sort_by_dirname_then_name() {
    let mut list = make_list(&["b/x2.jpg", "a/y.jpg", "b/x10.jpg", "a/x.jpg"]);
    list.sort_by("dirname", false);
    let paths: Vec<_> = list.files().iter().map(|f| f.path.clone()).collect();
    let expected: Vec<PathBuf> = ["a/x.jpg", "a/y.jpg", "b/x2.jpg", "b/x10.jpg"]
        .iter()
        .map(PathBuf::from)
        .collect();
    assert_eq!(paths, expected);
}

#[test]
fn sort_by_filename_uses_the_whole_path() {
    let mut list = make_list(&["b/a.jpg", "a/z.jpg"]);
    list.sort_by("filename", false);
    assert_eq!(names(&list), ["z.jpg", "a.jpg"]);
}

#[test]
fn sort_format_puts_files_without_extension_first() {
    let mut list = make_list(&["b.PNG", "noext", "a.jpg", "a.png"]);
    list.sort_by("format", false);
    assert_eq!(names(&list), ["noext", "a.jpg", "a.png", "b.PNG"]);
}

#[test]
fn sort_by_size_and_mtime_read_file_metadata() {
    use std::time::{Duration, SystemTime};
    let dir = tempfile::tempdir().unwrap();
    let base = SystemTime::now() - Duration::from_secs(3600);
    // name, length, age order
    for (name, len, minute) in [("a.jpg", 30, 2u64), ("b.jpg", 10, 0), ("c.jpg", 20, 1)] {
        let path = dir.path().join(name);
        std::fs::write(&path, vec![0u8; len]).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(base + Duration::from_secs(60 * minute))
            .unwrap();
    }
    let paths: Vec<String> = ["a.jpg", "b.jpg", "c.jpg"]
        .iter()
        .map(|n| dir.path().join(n).to_string_lossy().into_owned())
        .collect();
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();

    let mut list = make_list(&paths);
    list.sort_by("size", false);
    assert_eq!(names(&list), ["b.jpg", "c.jpg", "a.jpg"]);

    let mut list = make_list(&paths);
    list.sort_by("mtime", true);
    assert_eq!(names(&list), ["a.jpg", "c.jpg", "b.jpg"]);
}

#[test]
fn sort_unknown_mode_falls_back_to_name() {
    let mut list = make_list(&["img10.jpg", "img2.jpg"]);
    list.sort_by("bogus", false);
    assert_eq!(names(&list), ["img2.jpg", "img10.jpg"]);
}

#[test]
fn retain_existing_keeps_the_current_file_selected() {
    let dir = tempfile::tempdir().unwrap();
    let names = ["a.jpg", "b.jpg", "c.jpg", "d.jpg"];
    for name in names {
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
    let mut list = FileList::empty();
    for name in names {
        list.append(FehFile::new(dir.path().join(name)));
    }
    list.set_current(2); // c.jpg
    std::fs::remove_file(dir.path().join("a.jpg")).unwrap();

    assert!(list.retain_existing());
    assert_eq!(list.len(), 3);
    assert_eq!(list.current().unwrap().name, "c.jpg");
}

#[test]
fn retain_existing_reports_a_removed_current_file() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.jpg", "b.jpg"] {
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
    let mut list = FileList::empty();
    list.append(FehFile::new(dir.path().join("a.jpg")));
    list.append(FehFile::new(dir.path().join("b.jpg")));
    list.set_current(1);
    std::fs::remove_file(dir.path().join("b.jpg")).unwrap();

    assert!(!list.retain_existing());
    assert_eq!(list.current().unwrap().name, "a.jpg");
}

#[test]
fn insert_shuffled_keeps_existing_order_and_current_file() {
    let mut list = FileList::empty();
    for name in ["a.jpg", "b.jpg", "c.jpg", "d.jpg"] {
        list.append(FehFile::new(std::path::PathBuf::from(name)));
    }
    list.set_current(1); // b.jpg
    for _ in 0..20 {
        let mut copy = FileList::empty();
        for file in list.files() {
            copy.append(file.clone());
        }
        copy.set_current(1);
        copy.insert_shuffled(vec![
            FehFile::new(std::path::PathBuf::from("x.jpg")),
            FehFile::new(std::path::PathBuf::from("y.jpg")),
        ]);
        let order: Vec<String> = copy.files().iter().map(|f| f.name.clone()).collect();
        assert_eq!(copy.current().unwrap().name, "b.jpg");
        // Old files keep their relative order.
        let old: Vec<&str> = order
            .iter()
            .map(String::as_str)
            .filter(|n| !n.starts_with(['x', 'y']))
            .collect();
        assert_eq!(old, ["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
        // New files land after the current one, so Next reaches them.
        let current = order.iter().position(|n| n == "b.jpg").unwrap();
        for new in ["x.jpg", "y.jpg"] {
            assert!(order.iter().position(|n| n == new).unwrap() > current);
        }
    }
}

#[test]
fn insert_shuffled_into_an_empty_list() {
    let mut list = FileList::empty();
    list.insert_shuffled(vec![FehFile::new(std::path::PathBuf::from("x.jpg"))]);
    assert_eq!(list.len(), 1);
    assert_eq!(list.current().unwrap().name, "x.jpg");
}

fn list_fixture() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("a.jpg");
    let spaced = dir.path().join(" b.jpg");
    std::fs::write(&plain, b"x").unwrap();
    std::fs::write(&spaced, b"x").unwrap();
    (dir, plain, spaced)
}

fn listed(list: &FileList) -> Vec<std::path::PathBuf> {
    list.files().iter().map(|f| f.path.clone()).collect()
}

#[test]
fn read_filelist_accepts_utf8_bom_and_keeps_leading_spaces() {
    let (dir, plain, spaced) = list_fixture();
    let list_path = dir.path().join("list.txt");
    let text = format!(
        "\u{feff}{}\r\n{}\r\n\r\n",
        plain.display(),
        spaced.display()
    );
    std::fs::write(&list_path, text).unwrap();
    let list = FileList::read_filelist(&list_path).unwrap();
    assert_eq!(listed(&list), [plain, spaced]);
}

#[test]
fn read_filelist_accepts_utf16_from_powershell() {
    let (dir, plain, spaced) = list_fixture();
    let list_path = dir.path().join("list.txt");
    let text = format!("{}\r\n{}\r\n", plain.display(), spaced.display());
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&list_path, bytes).unwrap();
    let list = FileList::read_filelist(&list_path).unwrap();
    assert_eq!(listed(&list), [plain, spaced]);
}

#[test]
fn read_filelist_reports_a_missing_or_binary_file() {
    let dir = tempfile::tempdir().unwrap();
    assert!(FileList::read_filelist(&dir.path().join("missing.txt")).is_err());
    let binary = dir.path().join("binary.txt");
    std::fs::write(&binary, [0xC3, 0x28, 0xA0]).unwrap();
    assert!(FileList::read_filelist(&binary).is_err());
}

#[test]
fn save_filelist_round_trips_and_leaves_no_temp_file() {
    let (dir, plain, spaced) = list_fixture();
    let mut list = FileList::empty();
    list.append(FehFile::new(plain.clone()));
    list.append(FehFile::new(spaced.clone()));
    let list_path = dir.path().join("saved.txt");
    std::fs::write(&list_path, "old contents").unwrap();
    list.save_filelist(&list_path).unwrap();
    assert!(!dir.path().join("saved.txt.tmp").exists());
    let reread = FileList::read_filelist(&list_path).unwrap();
    assert_eq!(listed(&reread), [plain, spaced]);
}

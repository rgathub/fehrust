//! Image loader integration tests (Windows only)
//! These tests verify that the image loading pipeline works correctly

#[cfg(target_os = "windows")]
mod tests {
    use assert_cmd::Command;
    use std::path::PathBuf;

    #[test]
    fn test_can_load_png() {
        let path = PathBuf::from("tests/fixtures/test_1x1.png");
        let expected_path = path.display().to_string();

        let mut cmd = Command::cargo_bin("fehrust").unwrap();
        cmd.arg("--loadable")
            .arg(&path)
            .assert()
            .success()
            .stdout(predicates::str::contains(expected_path));
    }

    fn list(paths: &[&str]) -> String {
        let output = Command::cargo_bin("fehrust")
            .unwrap()
            .arg("--list")
            .args(paths)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn list_reports_the_decoded_size_of_each_format() {
        let output = list(&[
            "tests/fixtures/test_1x1.png",
            "tests/fixtures/no_orientation.jpg",
            "tests/fixtures/orientation_6.tif",
        ]);
        for (name, size) in [
            ("test_1x1.png", "1x1"),
            ("no_orientation.jpg", "32x16"),
            ("orientation_6.tif", "2x1"),
        ] {
            let line = output
                .lines()
                .find(|line| line.contains(name))
                .unwrap_or_else(|| panic!("{name} missing from:\n{output}"));
            assert_eq!(line.split('\t').nth(1), Some(size), "{line}");
        }
    }

    #[test]
    fn loadable_and_unloadable_split_images_from_other_files() {
        let dir = tempfile::tempdir().unwrap();
        // An image name with nothing an image decoder can read.
        let broken = dir.path().join("broken.png");
        std::fs::write(&broken, b"not a png").unwrap();
        let png = "tests/fixtures/test_1x1.png";
        let run = |flag: &str| {
            let output = Command::cargo_bin("fehrust")
                .unwrap()
                .arg(flag)
                .arg(png)
                .arg(&broken)
                .output()
                .unwrap();
            String::from_utf8(output.stdout).unwrap()
        };
        let loadable = run("--loadable");
        assert!(loadable.contains("test_1x1.png"), "{loadable}");
        assert!(!loadable.contains("broken.png"), "{loadable}");
        let unloadable = run("--unloadable");
        assert!(unloadable.contains("broken.png"), "{unloadable}");
        assert!(!unloadable.contains("test_1x1.png"), "{unloadable}");
    }
}

// The WIC loading pipeline is exercised through the CLI's --loadable mode.

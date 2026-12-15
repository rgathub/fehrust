//! Video playback through a runtime-loaded libmpv.

pub mod ffi;
pub mod player;
pub mod view;

#[cfg(test)]
mod tests {
    use super::ffi::{MpvLib, VideoError};

    #[test]
    fn load_from_empty_dir_reports_missing_library() {
        let dir = tempfile::tempdir().unwrap();
        let err = MpvLib::load_from(dir.path()).err().expect("load must fail");
        assert_eq!(err, VideoError::MissingLibrary);
        assert_eq!(
            err.to_string(),
            "Video playback needs libmpv-2.dll next to fehrust.exe"
        );
    }
}

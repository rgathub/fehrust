use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{E_FAIL, GENERIC_ACCESS_RIGHTS};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::*;

use crate::image_loader::ImageLoader;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

/// WIC metadata query for the EXIF Orientation tag (274) in a JPEG.
const JPEG_ORIENTATION_QUERY: &str = "/app1/ifd/{ushort=274}";

/// Rotation direction for saving a rotated image
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotateDirection {
    Clockwise90,
    CounterClockwise90,
}

/// How a rotation was written to disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotateMethod {
    /// Only the EXIF Orientation tag changed; pixel data is untouched.
    Lossless,
    /// Pixels were rotated and the file was re-encoded.
    Reencoded,
}

impl RotateDirection {
    pub fn to_wic_transform(self) -> WICBitmapTransformOptions {
        match self {
            RotateDirection::Clockwise90 => WICBitmapTransformRotate90,
            RotateDirection::CounterClockwise90 => WICBitmapTransformRotate270,
        }
    }

    /// The EXIF orientation that results from applying this rotation on top
    /// of an image currently displayed with orientation `current`.
    pub fn apply_to_orientation(self, current: u16) -> u16 {
        let cw = match current {
            1 => 6,
            6 => 3,
            3 => 8,
            8 => 1,
            2 => 7,
            7 => 4,
            4 => 5,
            5 => 2,
            _ => 6,
        };
        match self {
            RotateDirection::Clockwise90 => cw,
            // Three clockwise turns make one counter-clockwise turn.
            RotateDirection::CounterClockwise90 => {
                let cw2 = RotateDirection::Clockwise90.apply_to_orientation(cw);
                RotateDirection::Clockwise90.apply_to_orientation(cw2)
            }
        }
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Removes the temp file on drop unless it was published.
struct TempFile(Option<PathBuf>);

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Create a uniquely named, empty sibling temp file with exclusive creation,
/// and only then arm the cleanup guard, so a failure never deletes a file
/// this call did not create.
fn reserve_temp_file(path: &Path) -> Result<(PathBuf, TempFile)> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for attempt in 0..16u32 {
        let candidate = path.with_file_name(format!(
            ".{name}.{}.{nanos}.{attempt}.fehrust_tmp",
            std::process::id()
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Ok((candidate.clone(), TempFile(Some(candidate)))),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(Error::new(E_FAIL, format!("Cannot create temp file: {e}")));
            }
        }
    }
    Err(Error::new(E_FAIL, "Cannot find a free temp file name"))
}

impl ImageLoader {
    /// Save a rotated image.
    ///
    /// JPEGs with an EXIF Orientation tag are rotated losslessly by rewriting
    /// that tag in place. Everything else is re-encoded through WIC, which is
    /// lossless for PNG/BMP/TIFF but lossy for JPEG.
    pub fn save_rotated(&self, path: &Path, direction: RotateDirection) -> Result<RotateMethod> {
        if self.try_rotate_jpeg_orientation(path, direction).is_ok() {
            return Ok(RotateMethod::Lossless);
        }
        self.reencode_rotated(path, direction.to_wic_transform())?;
        Ok(RotateMethod::Reencoded)
    }

    fn try_rotate_jpeg_orientation(&self, path: &Path, direction: RotateDirection) -> Result<()> {
        unsafe {
            let path_wide = wide(path);
            let decoder = self.wic_factory().CreateDecoderFromFilename(
                PCWSTR(path_wide.as_ptr()),
                None,
                GENERIC_ACCESS_RIGHTS(GENERIC_READ | GENERIC_WRITE),
                WICDecodeMetadataCacheOnDemand,
            )?;
            if decoder.GetContainerFormat()? != GUID_ContainerFormatJpeg {
                return Err(Error::new(E_FAIL, "not a JPEG"));
            }
            let frame = decoder.GetFrame(0)?;
            let query = HSTRING::from(JPEG_ORIENTATION_QUERY);

            // Only proceed if the tag already exists: the fast encoder can
            // update it in place without rewriting the file.
            let mut current = PROPVARIANT::default();
            frame
                .GetMetadataQueryReader()?
                .GetMetadataByName(&query, &mut current)?;
            let current = u16::try_from(&current)?;

            let new_value = PROPVARIANT::from(direction.apply_to_orientation(current));
            let fast = self
                .wic_factory()
                .CreateFastMetadataEncoderFromFrameDecode(&frame)?;
            fast.GetMetadataQueryWriter()?
                .SetMetadataByName(&query, &new_value)?;
            fast.Commit()
        }
    }

    fn reencode_rotated(&self, path: &Path, transform: WICBitmapTransformOptions) -> Result<()> {
        let (tmp_path, mut tmp_guard) = reserve_temp_file(path)?;

        // Every WIC object referencing the source file lives in this scope,
        // so the file handle is closed before the rename below.
        unsafe {
            let path_wide = wide(path);
            let decoder = self.wic_factory().CreateDecoderFromFilename(
                PCWSTR(path_wide.as_ptr()),
                None,
                GENERIC_ACCESS_RIGHTS(GENERIC_READ),
                WICDecodeMetadataCacheOnDemand,
            )?;
            // Only one frame is written back, so saving an animated GIF or a
            // multi-page TIFF would discard the rest of the file.
            let frame_count = decoder.GetFrameCount()?;
            if frame_count > 1 {
                return Err(Error::new(
                    E_FAIL,
                    format!("file has {frame_count} frames; saving would keep only the first"),
                ));
            }
            let frame = decoder.GetFrame(0)?;

            let rotator: IWICBitmapFlipRotator = self.wic_factory().CreateBitmapFlipRotator()?;
            rotator.Initialize(&frame, transform)?;

            let container_format = decoder.GetContainerFormat()?;
            let tmp_wide = wide(&tmp_path);
            let encoder: IWICBitmapEncoder = self
                .wic_factory()
                .CreateEncoder(&container_format, std::ptr::null())?;
            let stream: IWICStream = self.wic_factory().CreateStream()?;
            stream.InitializeFromFilename(PCWSTR(tmp_wide.as_ptr()), GENERIC_WRITE)?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;

            let mut frame_encode: Option<IWICBitmapFrameEncode> = None;
            encoder.CreateNewFrame(&mut frame_encode, std::ptr::null_mut())?;
            let frame_encode =
                frame_encode.ok_or_else(|| Error::new(E_FAIL, "encoder returned no frame"))?;
            frame_encode.Initialize(None)?;

            let mut w = 0u32;
            let mut h = 0u32;
            rotator.GetSize(&mut w, &mut h)?;
            frame_encode.SetSize(w, h)?;

            let mut pixel_format = rotator.GetPixelFormat()?;
            frame_encode.SetPixelFormat(&mut pixel_format)?;

            frame_encode.WriteSource(&rotator, std::ptr::null())?;
            frame_encode.Commit()?;
            encoder.Commit()?;
        }

        std::fs::rename(&tmp_path, path)
            .map_err(|e| Error::new(E_FAIL, format!("Failed to replace file: {e}")))?;
        tmp_guard.0 = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::RotateDirection::*;
    use super::reserve_temp_file;
    use crate::exif::exif_orientation_to_rotation;

    type M = [[i32; 2]; 2];

    fn mul(a: M, b: M) -> M {
        let mut r = [[0; 2]; 2];
        for i in 0..2 {
            for j in 0..2 {
                r[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j];
            }
        }
        r
    }

    /// Clockwise rotation in screen (y-down) coordinates.
    fn rot_cw(degrees: f64) -> M {
        match degrees as i32 {
            0 => [[1, 0], [0, 1]],
            90 => [[0, -1], [1, 0]],
            180 => [[-1, 0], [0, -1]],
            270 => [[0, 1], [-1, 0]],
            d => panic!("unexpected angle {d}"),
        }
    }

    /// The transform the renderer applies for an orientation:
    /// flip first, then rotate.
    fn display(orientation: u16) -> M {
        let (deg, fh, fv) = exif_orientation_to_rotation(orientation);
        let flip = [[if fh { -1 } else { 1 }, 0], [0, if fv { -1 } else { 1 }]];
        mul(rot_cw(deg), flip)
    }

    #[test]
    fn rotating_turns_the_displayed_image_the_expected_way() {
        for start in 1..=8u16 {
            assert_eq!(
                display(Clockwise90.apply_to_orientation(start)),
                mul(rot_cw(90.0), display(start)),
                "clockwise from {start}"
            );
            assert_eq!(
                display(CounterClockwise90.apply_to_orientation(start)),
                mul(rot_cw(270.0), display(start)),
                "counter-clockwise from {start}"
            );
        }
    }

    /// A 1x1 GIF with the given number of frames.
    fn gif(frames: usize) -> Vec<u8> {
        let mut data = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff".to_vec();
        for _ in 0..frames {
            data.extend_from_slice(b"\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00");
        }
        data.push(0x3b);
        data
    }

    #[test]
    fn save_rotated_leaves_multi_frame_files_untouched() {
        let loader = crate::image_loader::ImageLoader::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("animated.gif");
        let original = gif(2);
        std::fs::write(&path, &original).unwrap();

        let err = loader.save_rotated(&path, Clockwise90).unwrap_err();
        assert!(err.message().contains("2 frames"), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        // The temp file must be cleaned up too.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn save_rotated_still_saves_single_frame_files() {
        let loader = crate::image_loader::ImageLoader::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.gif");
        std::fs::write(&path, gif(1)).unwrap();

        loader.save_rotated(&path, Clockwise90).unwrap();
        assert_eq!(loader.get_dimensions(&path).unwrap(), (1, 1));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn reserve_temp_file_never_reuses_an_existing_path() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("a.jpg");
        let (first, guard) = reserve_temp_file(&image).unwrap();
        let (second, _guard2) = reserve_temp_file(&image).unwrap();
        assert_ne!(first, second);
        drop(guard);
        assert!(!first.exists());
        assert!(second.exists());
    }

    #[test]
    fn four_clockwise_turns_are_identity() {
        for start in 1..=8u16 {
            let mut o = start;
            for _ in 0..4 {
                o = Clockwise90.apply_to_orientation(o);
            }
            assert_eq!(o, start);
        }
    }

    #[test]
    fn counter_clockwise_undoes_clockwise() {
        for start in 1..=8u16 {
            let cw = Clockwise90.apply_to_orientation(start);
            assert_eq!(CounterClockwise90.apply_to_orientation(cw), start);
        }
    }

    #[test]
    fn clockwise_from_normal_is_orientation_6() {
        assert_eq!(Clockwise90.apply_to_orientation(1), 6);
        assert_eq!(CounterClockwise90.apply_to_orientation(1), 8);
    }
}

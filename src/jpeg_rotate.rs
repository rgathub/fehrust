use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{E_FAIL, GENERIC_ACCESS_RIGHTS};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::*;

use crate::exif::{exif_orientation_to_rotation, read_exif};
use crate::image_loader::ImageLoader;
use crate::paths::wide;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

/// WIC metadata query for the EXIF Orientation tag (274) in a JPEG.
const JPEG_ORIENTATION_QUERY: PCWSTR = w!("/app1/ifd/{ushort=274}");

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
    /// The flip, then the rotation, that turn raw pixels with the given
    /// orientation into the rotated image.
    fn wic_transforms(
        self,
        orientation: u16,
    ) -> (WICBitmapTransformOptions, WICBitmapTransformOptions) {
        let (degrees, flip_h, flip_v) =
            exif_orientation_to_rotation(self.apply_to_orientation(orientation));
        let flip = match (flip_h, flip_v) {
            (true, _) => WICBitmapTransformFlipHorizontal,
            (_, true) => WICBitmapTransformFlipVertical,
            _ => WICBitmapTransformRotate0,
        };
        let rotate = match degrees as u32 {
            90 => WICBitmapTransformRotate90,
            180 => WICBitmapTransformRotate180,
            270 => WICBitmapTransformRotate270,
            _ => WICBitmapTransformRotate0,
        };
        (flip, rotate)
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
    /// lossless for PNG/BMP/TIFF but lossy for JPEG. A JPEG that has the tag
    /// is never re-encoded: if the tag can't be written, this fails.
    pub fn save_rotated(&self, path: &Path, direction: RotateDirection) -> Result<RotateMethod> {
        if let Some(current) = self.jpeg_orientation(path)? {
            self.write_jpeg_orientation(path, direction.apply_to_orientation(current))?;
            return Ok(RotateMethod::Lossless);
        }
        self.reencode_rotated(path, direction)?;
        Ok(RotateMethod::Reencoded)
    }

    fn open_decoder(&self, path: &Path, access: u32) -> Result<IWICBitmapDecoder> {
        let path_wide = wide(path);
        unsafe {
            self.wic_factory().CreateDecoderFromFilename(
                PCWSTR(path_wide.as_ptr()),
                None,
                GENERIC_ACCESS_RIGHTS(access),
                WICDecodeMetadataCacheOnDemand,
            )
        }
    }

    /// The EXIF orientation, or `None` if this isn't a JPEG with that tag.
    fn jpeg_orientation(&self, path: &Path) -> Result<Option<u16>> {
        let decoder = self.open_decoder(path, GENERIC_READ)?;
        unsafe {
            if decoder.GetContainerFormat()? != GUID_ContainerFormatJpeg {
                return Ok(None);
            }
            let Ok(reader) = decoder.GetFrame(0)?.GetMetadataQueryReader() else {
                return Ok(None);
            };
            let mut value = PROPVARIANT::default();
            if reader
                .GetMetadataByName(JPEG_ORIENTATION_QUERY, &mut value)
                .is_err()
            {
                return Ok(None);
            }
            Ok(Some(u16::try_from(&value)?))
        }
    }

    /// Update an existing orientation tag without touching the image data.
    fn write_jpeg_orientation(&self, path: &Path, orientation: u16) -> Result<()> {
        let decoder = self.open_decoder(path, GENERIC_READ | GENERIC_WRITE)?;
        unsafe {
            let frame = decoder.GetFrame(0)?;
            let fast = self
                .wic_factory()
                .CreateFastMetadataEncoderFromFrameDecode(&frame)?;
            fast.GetMetadataQueryWriter()?
                .SetMetadataByName(JPEG_ORIENTATION_QUERY, &PROPVARIANT::from(orientation))?;
            fast.Commit()
        }
    }

    /// Carry EXIF/XMP and the colour profile over to a re-encoded JPEG.
    /// Best effort: a file with odd metadata can still be rotated.
    fn copy_jpeg_metadata(&self, from: &IWICBitmapFrameDecode, to: &IWICBitmapFrameEncode) {
        unsafe {
            if let Ok(reader) = from.cast::<IWICMetadataBlockReader>()
                && let Ok(writer) = to.cast::<IWICMetadataBlockWriter>()
            {
                let _ = writer.InitializeFromBlockReader(&reader);
            }
            let mut count = 0u32;
            if from.GetColorContexts(&mut [], &mut count).is_ok() && count > 0 {
                let mut profiles: Vec<_> = (0..count)
                    .map(|_| self.wic_factory().CreateColorContext().ok())
                    .collect();
                if from.GetColorContexts(&mut profiles, &mut count).is_ok() {
                    let _ = to.SetColorContexts(&profiles);
                }
            }
        }
    }

    fn reencode_rotated(&self, path: &Path, direction: RotateDirection) -> Result<()> {
        // Rewrite the file a symlink points to, not the link itself.
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let path = resolved.as_path();
        // The new file has no orientation tag, so bake in the orientation the
        // viewer was applying, on top of the requested turn.
        let orientation = read_exif(path).map_or(1, |info| info.orientation);
        let (flip, rotate) = direction.wic_transforms(orientation);
        let (tmp_path, mut tmp_guard) = reserve_temp_file(path)?;

        // Every WIC object referencing the source file lives in this scope,
        // so the file handle is closed before the rename below.
        unsafe {
            let decoder = self.open_decoder(path, GENERIC_READ)?;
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
            let flipper: IWICBitmapFlipRotator = self.wic_factory().CreateBitmapFlipRotator()?;
            flipper.Initialize(&frame, flip)?;
            rotator.Initialize(&flipper, rotate)?;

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

            if container_format == GUID_ContainerFormatJpeg && orientation == 1 {
                self.copy_jpeg_metadata(&frame, &frame_encode);
            }

            frame_encode.WriteSource(&rotator, std::ptr::null())?;
            frame_encode.Commit()?;
            encoder.Commit()?;
        }

        replace_file(path, &tmp_path)
            .map_err(|e| Error::new(E_FAIL, format!("Failed to replace file: {e}")))?;
        tmp_guard.0 = None;
        Ok(())
    }
}

/// Puts `replacement` in place of `original`. `ReplaceFileW` keeps the
/// original's creation time, security settings and alternate streams, which
/// a plain rename would drop; a rename is the fallback where it fails.
fn replace_file(original: &Path, replacement: &Path) -> std::io::Result<()> {
    use windows::Win32::Storage::FileSystem::{REPLACE_FILE_FLAGS, ReplaceFileW};
    let original_w = wide(original);
    let replacement_w = wide(replacement);
    let replaced = unsafe {
        ReplaceFileW(
            PCWSTR(original_w.as_ptr()),
            PCWSTR(replacement_w.as_ptr()),
            PCWSTR::null(),
            REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    };
    match replaced {
        Ok(()) => Ok(()),
        Err(_) => std::fs::rename(replacement, original),
    }
}

#[cfg(test)]
mod tests {
    use super::RotateDirection::*;
    use super::*;

    #[test]
    fn replace_file_swaps_contents_and_keeps_creation_time() {
        use std::time::{Duration, SystemTime};
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("photo.jpg");
        let replacement = dir.path().join("photo.jpg.tmp");
        std::fs::write(&original, b"old").unwrap();
        let created = SystemTime::now() - Duration::from_secs(86_400 * 30);
        {
            use std::os::windows::fs::FileTimesExt;
            let file = std::fs::File::options()
                .write(true)
                .open(&original)
                .unwrap();
            file.set_times(std::fs::FileTimes::new().set_created(created))
                .unwrap();
        }
        std::fs::write(&replacement, b"new").unwrap();

        replace_file(&original, &replacement).unwrap();

        assert_eq!(std::fs::read(&original).unwrap(), b"new");
        assert!(!replacement.exists());
        let kept = std::fs::metadata(&original).unwrap().created().unwrap();
        let drift = kept.duration_since(created).unwrap_or_default();
        assert!(
            drift < Duration::from_secs(2),
            "creation time changed by {drift:?}"
        );
    }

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

    /// The flip-then-rotate that re-encoding applies to raw pixels must give
    /// what the viewer shows after the turn, for every starting orientation,
    /// including the mirrored ones (2, 4, 5, 7) where the order matters.
    #[test]
    fn reencode_transforms_match_the_displayed_result_for_every_orientation() {
        let wic = |t| match t {
            t if t == WICBitmapTransformRotate0 => [[1, 0], [0, 1]],
            t if t == WICBitmapTransformRotate90 => rot_cw(90.0),
            t if t == WICBitmapTransformRotate180 => rot_cw(180.0),
            t if t == WICBitmapTransformRotate270 => rot_cw(270.0),
            t if t == WICBitmapTransformFlipHorizontal => [[-1, 0], [0, 1]],
            t if t == WICBitmapTransformFlipVertical => [[1, 0], [0, -1]],
            t => panic!("unexpected transform {t:?}"),
        };
        for direction in [Clockwise90, CounterClockwise90] {
            for start in 1..=8u16 {
                let (flip, rotate) = direction.wic_transforms(start);
                assert_eq!(
                    mul(wic(rotate), wic(flip)),
                    display(direction.apply_to_orientation(start)),
                    "{direction:?} from {start}"
                );
            }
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

    /// Copy a fixture somewhere it can be modified.
    fn fixture(name: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::copy(Path::new("tests/fixtures").join(name), &path).unwrap();
        (dir, path)
    }

    #[test]
    fn tagged_jpeg_is_rotated_by_changing_only_the_tag() {
        let loader = ImageLoader::new().unwrap();
        let (_dir, path) = fixture("orientation_6.jpg");
        let before = std::fs::read(&path).unwrap();

        let method = loader.save_rotated(&path, Clockwise90).unwrap();

        assert_eq!(method, RotateMethod::Lossless);
        assert_eq!(read_exif(&path).unwrap().orientation, 3);
        let after = std::fs::read(&path).unwrap();
        assert_eq!(before.len(), after.len());
        let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 1);
    }

    #[test]
    fn tagged_jpeg_is_not_reencoded_when_it_cannot_be_written() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_DELETE: u32 = 4;

        let loader = ImageLoader::new().unwrap();
        let (_dir, path) = fixture("orientation_6.jpg");
        let before = std::fs::read(&path).unwrap();
        let reader = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .open(&path)
            .unwrap();

        assert!(loader.save_rotated(&path, Clockwise90).is_err());
        drop(reader);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn reencoded_jpeg_keeps_its_metadata_and_colour_profile() {
        let loader = ImageLoader::new().unwrap();
        let (_dir, path) = fixture("no_orientation.jpg");

        let method = loader.save_rotated(&path, Clockwise90).unwrap();

        assert_eq!(method, RotateMethod::Reencoded);
        assert_eq!(loader.get_dimensions(&path).unwrap(), (16, 32));
        let make = read_exif(&path).unwrap().camera_make.unwrap();
        assert!(make.contains("TestCam"), "{make}");
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.windows(11).any(|w| w == b"ICC_PROFILE"));
    }

    #[test]
    fn reencoding_bakes_in_the_displayed_orientation() {
        let loader = ImageLoader::new().unwrap();
        let (_dir, path) = fixture("orientation_6.tif");

        loader.save_rotated(&path, Clockwise90).unwrap();

        // Raw red|blue shown at 90 degrees, turned 90 more: upside down.
        let image = loader.decode_pixels(&path, &|| false).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.pixels, [255, 0, 0, 255, 0, 0, 255, 255]);
        assert_eq!(read_exif(&path).map_or(1, |info| info.orientation), 1);
    }
}

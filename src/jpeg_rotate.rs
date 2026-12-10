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
        let tmp_path = path.with_file_name(format!(
            ".{}.fehrust_tmp",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        let mut tmp_guard = TempFile(Some(tmp_path.clone()));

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

use std::path::Path;

use crate::animation::{Animation, AnimationFrame, Compositor, Disposal, RawFrame, gif_delay};

use windows::{
    Win32::Foundation::{E_FAIL, GENERIC_ACCESS_RIGHTS},
    Win32::Graphics::Imaging::D2D::IWICImagingFactory2,
    Win32::Graphics::Imaging::*,
    Win32::System::Com::StructuredStorage::PROPVARIANT,
    Win32::System::Com::*,
    Win32::System::Variant::{VT_UI1, VT_VECTOR},
    core::*,
};

use std::os::windows::ffi::OsStrExt;

const MAX_DECODED_PIXELS: u64 = 100_000_000;
const MAX_DECODED_BYTES: u64 = 512 * 1024 * 1024;

pub struct ImageLoader {
    wic_factory: IWICImagingFactory2,
    _com_guard: ComGuard,
}

pub struct LoadedImage {
    pub width: u32,
    pub height: u32,
    pub wic_bitmap: IWICFormatConverter,
    _pixels: Option<Vec<u8>>,
}

pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// Set for animated GIFs; `pixels` is then the first frame.
    pub animation: Option<Animation>,
}

/// Read an integer metadata value such as `/grctlext/Delay`.
fn metadata_u16(reader: &IWICMetadataQueryReader, query: PCWSTR) -> Option<u16> {
    let mut value = PROPVARIANT::default();
    unsafe { reader.GetMetadataByName(query, &mut value) }.ok()?;
    u16::try_from(&value).ok()
}

/// Read a byte-array metadata value such as `/appext/Data`.
fn metadata_bytes(reader: &IWICMetadataQueryReader, query: PCWSTR) -> Option<Vec<u8>> {
    let mut value = PROPVARIANT::default();
    unsafe {
        reader.GetMetadataByName(query, &mut value).ok()?;
        let inner = &value.Anonymous.Anonymous;
        if inner.vt.0 != VT_VECTOR.0 | VT_UI1.0 {
            return None;
        }
        let bytes = inner.Anonymous.caub;
        if bytes.pElems.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts(bytes.pElems, bytes.cElems as usize).to_vec())
    }
}

/// How many times a GIF plays, or `None` to loop forever.
fn gif_plays(reader: &IWICMetadataQueryReader) -> Option<u32> {
    let Some(application) = metadata_bytes(reader, w!("/appext/Application")) else {
        // No loop extension means the animation plays once.
        return Some(1);
    };
    if application != b"NETSCAPE2.0" && application != b"ANIMEXTS1.0" {
        // Some other extension came first and may hide the loop count.
        return None;
    }
    // Data is [block size, 1, count low, count high, ...].
    match metadata_bytes(reader, w!("/appext/Data")).as_deref() {
        Some([_, 1, low, high, ..]) => match u16::from_le_bytes([*low, *high]) {
            0 => None,
            repeats => Some(u32::from(repeats) + 1),
        },
        _ => None,
    }
}

struct ComGuard;

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

impl ImageLoader {
    pub fn new() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let com_guard = ComGuard;

            let wic_factory: IWICImagingFactory2 =
                CoCreateInstance(&CLSID_WICImagingFactory2, None, CLSCTX_INPROC_SERVER)?;

            Ok(Self {
                wic_factory,
                _com_guard: com_guard,
            })
        }
    }

    pub fn load(&self, path: &Path) -> Result<LoadedImage> {
        unsafe {
            let path_wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let path_str = PCWSTR(path_wide.as_ptr());

            let decoder = self.wic_factory.CreateDecoderFromFilename(
                path_str,
                None,
                GENERIC_ACCESS_RIGHTS(0x80000000), // GENERIC_READ
                WICDecodeMetadataCacheOnDemand,
            )?;

            let frame = decoder.GetFrame(0)?;

            let mut width = 0u32;
            let mut height = 0u32;
            frame.GetSize(&mut width, &mut height)?;

            let converter = self.wic_factory.CreateFormatConverter()?;
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )?;

            Ok(LoadedImage {
                width,
                height,
                wic_bitmap: converter,
                _pixels: None,
            })
        }
    }

    /// Decode pixels without returning COM interfaces across thread
    /// boundaries. The returned buffer is safe to send to a worker result.
    ///
    /// Animated GIFs are decoded in full; `cancelled` is polled between
    /// frames so a long one can be abandoned.
    pub fn decode_pixels(&self, path: &Path, cancelled: &dyn Fn() -> bool) -> Result<DecodedImage> {
        unsafe {
            let path_wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let decoder = self.wic_factory.CreateDecoderFromFilename(
                PCWSTR(path_wide.as_ptr()),
                None,
                GENERIC_ACCESS_RIGHTS(0x80000000),
                WICDecodeMetadataCacheOnDemand,
            )?;
            if decoder.GetContainerFormat()? == GUID_ContainerFormatGif
                && decoder.GetFrameCount()? > 1
            {
                match self.decode_gif(&decoder, cancelled) {
                    Ok(decoded) => return Ok(decoded),
                    Err(error) if cancelled() => return Err(error),
                    Err(error) => {
                        eprintln!("Showing {} as a still image: {error}", path.display());
                    }
                }
            }
            let frame = decoder.GetFrame(0)?;
            let (width, height, pixels) = self.frame_pixels(&frame)?;
            Ok(DecodedImage {
                width,
                height,
                pixels,
                animation: None,
            })
        }
    }

    /// Decode and composite every frame of an animated GIF.
    fn decode_gif(
        &self,
        decoder: &IWICBitmapDecoder,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<DecodedImage> {
        let (reader, frame_count) =
            unsafe { (decoder.GetMetadataQueryReader()?, decoder.GetFrameCount()?) };
        let width = u32::from(metadata_u16(&reader, w!("/logscrdesc/Width")).unwrap_or(0));
        let height = u32::from(metadata_u16(&reader, w!("/logscrdesc/Height")).unwrap_or(0));
        if width == 0 || height == 0 {
            return Err(Error::new(E_FAIL, "GIF has no canvas size"));
        }
        let total_bytes = u64::from(width) * u64::from(height) * 4 * u64::from(frame_count);
        if total_bytes > MAX_DECODED_BYTES {
            return Err(Error::new(E_FAIL, "animation exceeds decoded size limits"));
        }

        let mut compositor = Compositor::new(width, height);
        let mut frames = Vec::with_capacity(frame_count as usize);
        for index in 0..frame_count {
            if cancelled() {
                return Err(Error::new(E_FAIL, "cancelled"));
            }
            match self.gif_frame(decoder, index) {
                Ok((raw, delay)) => frames.push(AnimationFrame {
                    pixels: compositor.push(&raw),
                    delay,
                }),
                // A truncated file still plays up to the damage.
                Err(_) if !frames.is_empty() => break,
                Err(error) => return Err(error),
            }
        }

        Ok(DecodedImage {
            width,
            height,
            pixels: frames[0].pixels.clone(),
            animation: (frames.len() > 1).then(|| Animation {
                frames,
                plays: gif_plays(&reader),
            }),
        })
    }

    fn gif_frame(
        &self,
        decoder: &IWICBitmapDecoder,
        index: u32,
    ) -> Result<(RawFrame, std::time::Duration)> {
        let frame = unsafe { decoder.GetFrame(index)? };
        let (width, height, pixels) = self.frame_pixels(&frame)?;
        let reader = unsafe { frame.GetMetadataQueryReader()? };
        let value = |query| metadata_u16(&reader, query).unwrap_or(0);
        let raw = RawFrame {
            left: u32::from(value(w!("/imgdesc/Left"))),
            top: u32::from(value(w!("/imgdesc/Top"))),
            width,
            height,
            pixels,
            disposal: Disposal::from_gif(value(w!("/grctlext/Disposal"))),
        };
        Ok((raw, gif_delay(value(w!("/grctlext/Delay")))))
    }

    /// Copy a frame out as tightly packed 32bpp premultiplied BGRA.
    fn frame_pixels(&self, frame: &IWICBitmapFrameDecode) -> Result<(u32, u32, Vec<u8>)> {
        unsafe {
            let mut width = 0u32;
            let mut height = 0u32;
            frame.GetSize(&mut width, &mut height)?;
            let pixels = u64::from(width) * u64::from(height);
            let bytes = pixels
                .checked_mul(4)
                .ok_or_else(|| Error::new(E_FAIL, "Image buffer is too large"))?;
            if pixels > MAX_DECODED_PIXELS || bytes > MAX_DECODED_BYTES {
                return Err(Error::new(E_FAIL, "Image exceeds decoded size limits"));
            }
            let converter = self.wic_factory.CreateFormatConverter()?;
            converter.Initialize(
                frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )?;
            let stride = width
                .checked_mul(4)
                .ok_or_else(|| Error::new(E_FAIL, "Image row is too large"))?;
            let size = stride
                .checked_mul(height)
                .ok_or_else(|| Error::new(E_FAIL, "Image buffer is too large"))?;
            let mut pixels = vec![0u8; size as usize];
            converter.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
            Ok((width, height, pixels))
        }
    }

    pub fn loaded_from_pixels(&self, decoded: DecodedImage) -> Result<LoadedImage> {
        unsafe {
            let stride = decoded
                .width
                .checked_mul(4)
                .ok_or_else(|| Error::new(E_FAIL, "Image row is too large"))?;
            let bitmap = self.wic_factory.CreateBitmapFromMemory(
                decoded.width,
                decoded.height,
                &GUID_WICPixelFormat32bppPBGRA,
                stride,
                &decoded.pixels,
            )?;
            let converter = self.wic_factory.CreateFormatConverter()?;
            converter.Initialize(
                &bitmap,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )?;
            Ok(LoadedImage {
                width: decoded.width,
                height: decoded.height,
                wic_bitmap: converter,
                _pixels: Some(decoded.pixels),
            })
        }
    }

    /// Get image dimensions without fully decoding
    pub fn get_dimensions(&self, path: &Path) -> Result<(u32, u32)> {
        unsafe {
            let path_wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();

            let decoder = self.wic_factory.CreateDecoderFromFilename(
                PCWSTR(path_wide.as_ptr()),
                None,
                GENERIC_ACCESS_RIGHTS(0x80000000), // GENERIC_READ
                WICDecodeMetadataCacheOnDemand,
            )?;

            let frame = decoder.GetFrame(0)?;
            let mut w = 0u32;
            let mut h = 0u32;
            frame.GetSize(&mut w, &mut h)?;
            Ok((w, h))
        }
    }

    /// Load an image scaled to fit within a thumbnail-sized square.
    pub fn load_thumbnail(&self, path: &Path, max_size: u32) -> Result<LoadedImage> {
        let image = self.load(path)?;
        let scale = (max_size as f32 / image.width as f32)
            .min(max_size as f32 / image.height as f32)
            .min(1.0);
        let width = ((image.width as f32 * scale).round() as u32).max(1);
        let height = ((image.height as f32 * scale).round() as u32).max(1);
        if width == image.width && height == image.height {
            return Ok(image);
        }

        unsafe {
            let scaler = self.wic_factory.CreateBitmapScaler()?;
            scaler.Initialize(
                &image.wic_bitmap,
                width,
                height,
                WICBitmapInterpolationModeFant,
            )?;
            let converter = self.wic_factory.CreateFormatConverter()?;
            converter.Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )?;
            Ok(LoadedImage {
                width,
                height,
                wic_bitmap: converter,
                _pixels: None,
            })
        }
    }

    /// Save image to a file using WIC encoder
    pub fn save(&self, image: &LoadedImage, path: &Path) -> Result<()> {
        unsafe {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("png")
                .to_lowercase();

            let container_format = match ext.as_str() {
                "jpg" | "jpeg" => &GUID_ContainerFormatJpeg,
                "bmp" => &GUID_ContainerFormatBmp,
                "gif" => &GUID_ContainerFormatGif,
                "tiff" | "tif" => &GUID_ContainerFormatTiff,
                _ => &GUID_ContainerFormatPng,
            };

            let stream: IWICStream = self.wic_factory.CreateStream()?;
            let path_wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            stream.InitializeFromFilename(
                PCWSTR(path_wide.as_ptr()),
                GENERIC_ACCESS_RIGHTS(0x40000000).0,
            )?; // GENERIC_WRITE

            let encoder: IWICBitmapEncoder = self
                .wic_factory
                .CreateEncoder(container_format, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;

            let mut frame: Option<IWICBitmapFrameEncode> = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or_else(|| {
                windows::core::Error::new(
                    windows::Win32::Foundation::E_FAIL,
                    "Failed to create encoder frame",
                )
            })?;
            frame.Initialize(None)?;
            frame.SetSize(image.width, image.height)?;

            let mut pixel_format = GUID_WICPixelFormat32bppPBGRA;
            frame.SetPixelFormat(&mut pixel_format)?;

            frame.WriteSource(&image.wic_bitmap, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()?;

            Ok(())
        }
    }

    pub fn wic_factory(&self) -> &IWICImagingFactory2 {
        &self.wic_factory
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> &'static Path {
        Path::new("tests/fixtures/test_1x1.png")
    }

    #[test]
    fn dimensions_and_thumbnail_loading_preserve_small_images() {
        let loader = ImageLoader::new().unwrap();
        assert_eq!(loader.get_dimensions(fixture()).unwrap(), (1, 1));
        let image = loader.load_thumbnail(fixture(), 120).unwrap();
        assert_eq!((image.width, image.height), (1, 1));
    }

    #[test]
    fn decoded_pixels_can_be_rehydrated_for_rendering() {
        let loader = ImageLoader::new().unwrap();
        let decoded = loader.decode_pixels(fixture(), &|| false).unwrap();
        assert_eq!((decoded.width, decoded.height), (1, 1));
        assert_eq!(decoded.pixels.len(), 4);
        let image = loader.loaded_from_pixels(decoded).unwrap();
        assert_eq!((image.width, image.height), (1, 1));
    }

    /// A 2x1 GIF: black at x=0, then white at x=1 (each frame is 1x1).
    fn animated_gif(loop_count: Option<u16>) -> Vec<u8> {
        let mut data = b"GIF89a\x02\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff".to_vec();
        if let Some(count) = loop_count {
            data.extend_from_slice(b"\x21\xff\x0bNETSCAPE2.0\x03\x01");
            data.extend_from_slice(&count.to_le_bytes());
            data.push(0);
        }
        for (left, delay, code) in [(0u8, 5u8, 0x44u8), (1, 20, 0x4c)] {
            data.extend_from_slice(&[0x21, 0xf9, 4, 0x04, delay, 0, 0, 0]);
            data.extend_from_slice(&[0x2c, left, 0, 0, 0, 1, 0, 1, 0, 0]);
            data.extend_from_slice(&[2, 2, code, 1, 0]);
        }
        data.push(0x3b);
        data
    }

    fn decode_bytes(data: &[u8], cancelled: bool) -> Result<DecodedImage> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.gif");
        std::fs::write(&path, data).unwrap();
        ImageLoader::new()
            .unwrap()
            .decode_pixels(&path, &|| cancelled)
    }

    #[test]
    fn animated_gif_frames_are_composited_with_their_delays() {
        let decoded = decode_bytes(&animated_gif(Some(0)), false).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 1));
        let animation = decoded.animation.unwrap();
        let delays: Vec<_> = animation
            .frames
            .iter()
            .map(|f| f.delay.as_millis())
            .collect();
        assert_eq!(delays, [50, 200]);
        assert_eq!(animation.frames[0].pixels, [0, 0, 0, 255, 0, 0, 0, 0]);
        assert_eq!(
            animation.frames[1].pixels,
            [0, 0, 0, 255, 255, 255, 255, 255]
        );
        assert_eq!(decoded.pixels, animation.frames[0].pixels);
    }

    #[test]
    fn gif_loop_count_is_read() {
        let plays = |count| {
            decode_bytes(&animated_gif(count), false)
                .unwrap()
                .animation
                .unwrap()
                .plays
        };
        assert_eq!(plays(Some(0)), None);
        assert_eq!(plays(Some(2)), Some(3));
        assert_eq!(plays(None), Some(1));
    }

    #[test]
    fn cancelled_gif_decode_returns_an_error() {
        assert!(decode_bytes(&animated_gif(None), true).is_err());
    }

    #[test]
    fn missing_images_return_errors_for_all_load_paths() {
        let loader = ImageLoader::new().unwrap();
        let missing = Path::new("tests/fixtures/does-not-exist.png");
        assert!(loader.load(missing).is_err());
        assert!(loader.decode_pixels(missing, &|| false).is_err());
        assert!(loader.get_dimensions(missing).is_err());
        assert!(loader.load_thumbnail(missing, 64).is_err());
    }

    #[test]
    fn save_uses_supported_output_containers() {
        let loader = ImageLoader::new().unwrap();
        let image = loader.load(fixture()).unwrap();
        let temp = tempfile::tempdir().unwrap();

        for extension in ["png", "jpg", "bmp", "gif", "tiff", "unknown"] {
            let output = temp.path().join(format!("output.{extension}"));
            loader.save(&image, &output).unwrap();
            assert!(output.is_file());
            assert!(std::fs::metadata(output).unwrap().len() > 0);
        }
    }
}

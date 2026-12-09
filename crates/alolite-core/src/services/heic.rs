//! HEIC/HEIF container detection and Windows WIC-backed first-frame decoding.
//! Avoids bundling `libheif`; on Windows, delegates to the OS Windows Imaging
//! Component (`IWICImagingFactory`) with strict dimension and allocation bounds.

use image::DynamicImage;

use crate::services::media_resources::MediaError;

const HEIF_BRANDS: [&[u8; 4]; 8] = [
    b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1",
];

/// Returns `true` if `bytes` begins with an ISO BMFF `ftyp` box whose major or
/// compatible brands identify a HEIC/HEIF image.
#[must_use]
pub fn is_heif_brand(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    let major = &bytes[8..12];
    if HEIF_BRANDS.iter().any(|b| *b == major) {
        return true;
    }
    let box_len = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let scan_end = box_len.clamp(12, bytes.len()).min(128);
    let mut offset = 16;
    while offset + 4 <= scan_end {
        let compat = &bytes[offset..offset + 4];
        if HEIF_BRANDS.iter().any(|b| *b == compat) {
            return true;
        }
        offset += 4;
    }
    false
}

/// Decodes the first frame of a HEIC/HEIF image into a bounded `DynamicImage`.
/// Currently supported on Windows via Windows Imaging Component (WIC).
pub fn decode_heic_to_dynamic_image(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<DynamicImage, MediaError> {
    if !is_heif_brand(bytes) {
        return Err(MediaError::Decoder);
    }
    platform::decode_heic(bytes, max_width, max_height)
}

#[cfg(target_os = "windows")]
mod platform {
    use image::{DynamicImage, RgbaImage};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };

    use crate::services::media_resources::MediaError;

    const MAX_DECODE_ALLOC_BYTES: u64 = 64 * 1024 * 1024;

    struct ComInitGuard {
        should_uninit: bool,
    }

    impl ComInitGuard {
        fn enter() -> Result<Self, MediaError> {
            // SAFETY: Initializes COM on the current blocking worker thread.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                Ok(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self {
                    should_uninit: false,
                })
            } else {
                Err(MediaError::Decoder)
            }
        }
    }

    impl Drop for ComInitGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                // SAFETY: Balanced with `CoInitializeEx` returning `S_OK` or `S_FALSE`.
                unsafe { CoUninitialize() };
            }
        }
    }

    pub(super) fn decode_heic(
        bytes: &[u8],
        max_width: u32,
        max_height: u32,
    ) -> Result<DynamicImage, MediaError> {
        let _com = ComInitGuard::enter()?;

        // SAFETY: COM is initialized on this thread and `CLSID_WICImagingFactory` is in-proc.
        let factory: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
                .map_err(|_| MediaError::Decoder)?;

        // SAFETY: `factory` is a valid WIC factory interface.
        let stream = unsafe { factory.CreateStream() }.map_err(|_| MediaError::Decoder)?;

        // SAFETY: `bytes` remains alive and immutable for the entire decode operation below.
        unsafe { stream.InitializeFromMemory(bytes) }.map_err(|_| MediaError::Decoder)?;

        // SAFETY: `stream` is initialized with the HEIC byte slice.
        let decoder = unsafe {
            factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
        }
        .map_err(|_| MediaError::Decoder)?;

        // SAFETY: Frame 0 is the primary image in a HEIC container.
        let frame = unsafe { decoder.GetFrame(0) }.map_err(|_| MediaError::Decoder)?;

        let mut width: u32 = 0;
        let mut height: u32 = 0;
        // SAFETY: `width` and `height` are valid stack out-pointers.
        unsafe { frame.GetSize(&mut width, &mut height) }.map_err(|_| MediaError::Decoder)?;

        if width == 0 || height == 0 {
            return Err(MediaError::Decoder);
        }
        if width > max_width || height > max_height {
            return Err(MediaError::TooLarge);
        }
        let stride = width.checked_mul(4).ok_or(MediaError::TooLarge)?;
        let alloc_bytes = u64::from(stride) * u64::from(height);
        if alloc_bytes > MAX_DECODE_ALLOC_BYTES {
            return Err(MediaError::TooLarge);
        }
        let buf_len = usize::try_from(alloc_bytes).map_err(|_| MediaError::TooLarge)?;

        // SAFETY: `factory` is valid.
        let converter =
            unsafe { factory.CreateFormatConverter() }.map_err(|_| MediaError::Decoder)?;

        // SAFETY: Converts `frame` to 32-bit RGBA8 without palette dithering.
        unsafe {
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
        }
        .map_err(|_| MediaError::Decoder)?;

        let mut rgba = vec![0u8; buf_len];
        // SAFETY: `rgba` has exact capacity `stride * height` bytes.
        unsafe { converter.CopyPixels(std::ptr::null(), stride, &mut rgba) }
            .map_err(|_| MediaError::Decoder)?;

        let img = RgbaImage::from_raw(width, height, rgba).ok_or(MediaError::Decoder)?;
        Ok(DynamicImage::ImageRgba8(img))
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use image::DynamicImage;

    use crate::services::media_resources::MediaError;

    pub(super) fn decode_heic(
        _bytes: &[u8],
        _max_width: u32,
        _max_height: u32,
    ) -> Result<DynamicImage, MediaError> {
        Err(MediaError::Decoder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_heif_brands_and_rejects_others() {
        assert!(is_heif_brand(
            b"\x00\x00\x00\x18ftypheic\x00\x00\x00\x00mif1heic"
        ));
        assert!(is_heif_brand(b"\x00\x00\x00\x18ftypheix\x00\x00\x00\x00"));
        assert!(is_heif_brand(b"\x00\x00\x00\x18ftypmif1\x00\x00\x00\x00"));
        assert!(is_heif_brand(
            b"\x00\x00\x00\x18ftypiso8\x00\x00\x00\x00heic"
        ));
        assert!(!is_heif_brand(
            b"\x00\x00\x00\x18ftypisom\x00\x00\x00\x00mp41"
        ));
        assert!(!is_heif_brand(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"));
        assert!(!is_heif_brand(b"short"));
    }
}

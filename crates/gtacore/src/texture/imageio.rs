//! Image import through the Windows Imaging Component; PNG files are written by png.rs.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.
use super::ImageRGBA;
use crate::Result;
use std::path::Path;

#[cfg(windows)]
mod wic {
    use super::*;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};

    fn hr<T>(what: &str, r: windows::core::Result<T>) -> Result<T> {
        r.map_err(|e| format!("{what} (HRESULT 0x{:08X})", e.code().0 as u32))
    }

    fn factory() -> Result<IWICImagingFactory> {
        // COM must be initialised on the calling thread. Repeated calls return S_FALSE, which is fine.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            hr("WIC factory creation failed", CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER))
        }
    }

    fn wide(p: &Path) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        p.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    fn open_frame(f: &IWICImagingFactory, file: &Path) -> Result<IWICBitmapFrameDecode> {
        let name = wide(file);
        unsafe {
            let decoder = hr(
                "Cannot open image",
                f.CreateDecoderFromFilename(PCWSTR(name.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand),
            )?;
            hr("Cannot decode image frame", decoder.GetFrame(0))
        }
    }

    fn frame_size(frame: &IWICBitmapFrameDecode) -> Result<(u32, u32)> {
        let (mut w, mut h) = (0, 0);
        unsafe { hr("Invalid image dimensions", frame.GetSize(&mut w, &mut h))? };
        if w == 0 || h == 0 {
            return Err("Invalid image dimensions".into());
        }
        Ok((w, h))
    }

    pub fn load_rgba(file: &Path) -> Result<ImageRGBA> {
        let f = factory()?;
        let frame = open_frame(&f, file)?;
        let (w, h) = frame_size(&frame)?;
        if u64::from(w) * u64::from(h) > 1 << 28 {
            return Err("Image is too large".into());
        }
        let mut out = ImageRGBA::new(w, h);
        unsafe {
            let conv = hr("Cannot create image converter", f.CreateFormatConverter())?;
            hr(
                "Cannot convert image to RGBA8",
                conv.Initialize(&frame, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom),
            )?;
            hr("Cannot read image pixels", conv.CopyPixels(std::ptr::null(), w * 4, &mut out.pixels))?;
        }
        Ok(out)
    }

    pub fn read_size(file: &Path) -> Option<(u32, u32)> {
        frame_size(&open_frame(&factory().ok()?, file).ok()?).ok()
    }
}

#[cfg(windows)]
pub use wic::{load_rgba, read_size};

#[cfg(not(windows))]
mod unsupported {
    use super::*;
    const MESSAGE: &str = "image files are only supported on Windows";
    pub fn load_rgba(_: &Path) -> Result<ImageRGBA> {
        Err(MESSAGE.into())
    }
    pub fn read_size(_: &Path) -> Option<(u32, u32)> {
        None
    }
}

#[cfg(not(windows))]
pub use unsupported::{load_rgba, read_size};
pub use super::png::save_png;

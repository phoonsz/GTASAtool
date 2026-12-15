//! Image import and PNG export through the Windows Imaging Component.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.
use super::ImageRGBA;
use crate::Result;
use std::path::Path;

#[cfg(windows)]
mod wic {
    use super::*;
    use windows::core::{Interface, GUID, PCWSTR};
    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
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

    pub fn save_png(file: &Path, image: &ImageRGBA) -> Result<()> {
        if !image.valid() {
            return Err("Invalid RGBA image".into());
        }
        let f = factory()?;
        let name = wide(file);
        unsafe {
            let stream = hr("Cannot create WIC stream", f.CreateStream())?;
            hr("Cannot create PNG file", stream.InitializeFromFilename(PCWSTR(name.as_ptr()), GENERIC_WRITE.0))?;
            let encoder = hr("Cannot create PNG encoder", f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()))?;
            hr("Cannot initialize PNG encoder", encoder.Initialize(&stream.cast::<windows::Win32::System::Com::IStream>().map_err(|e| e.to_string())?, WICBitmapEncoderNoCache))?;
            let mut frame = None;
            let mut props = None;
            hr("Cannot create PNG frame", encoder.CreateNewFrame(&mut frame, &mut props))?;
            let frame = frame.ok_or("Cannot create PNG frame")?;
            hr("Cannot initialize PNG frame", frame.Initialize(props.as_ref()))?;
            hr("Cannot set PNG dimensions", frame.SetSize(image.width, image.height))?;
            let mut format: GUID = GUID_WICPixelFormat32bppRGBA;
            hr("Cannot set PNG pixel format", frame.SetPixelFormat(&mut format))?;
            // The PNG encoder has no RGBA format: it switches to 32bppBGRA, so write what it chose.
            let converted;
            let source: &[u8] = if format == GUID_WICPixelFormat32bppBGRA {
                let mut c = image.pixels.clone();
                c.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                converted = c;
                &converted
            } else if format == GUID_WICPixelFormat32bppRGBA {
                &image.pixels
            } else {
                return Err("PNG encoder does not support an RGBA8 compatible pixel format".into());
            };
            hr("Cannot write PNG pixels", frame.WritePixels(image.height, image.width * 4, source))?;
            hr("Cannot finalize PNG frame", frame.Commit())?;
            hr("Cannot finalize PNG", encoder.Commit())?;
        }
        Ok(())
    }
}

#[cfg(windows)]
pub use wic::{load_rgba, read_size, save_png};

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
    pub fn save_png(_: &Path, _: &ImageRGBA) -> Result<()> {
        Err(MESSAGE.into())
    }
}

#[cfg(not(windows))]
pub use unsupported::{load_rgba, read_size, save_png};

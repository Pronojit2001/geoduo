use crate::ScreenCapture;
use anyhow::{Context, Result};
use image::{Rgba, RgbaImage};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HGDIOBJ, ReleaseDC, SRCCOPY,
    SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

pub struct WinCapture;

impl ScreenCapture for WinCapture {
    fn capture_screen(&self) -> Result<RgbaImage> {
        unsafe {
            let width = GetSystemMetrics(SM_CXSCREEN);
            let height = GetSystemMetrics(SM_CYSCREEN);
            anyhow::ensure!(
                width > 0 && height > 0,
                "invalid screen dimensions {width}x{height}"
            );

            let screen_dc = GetDC(None);
            anyhow::ensure!(!screen_dc.0.is_null(), "GetDC(NULL) failed");
            let mem_dc = CreateCompatibleDC(screen_dc);
            anyhow::ensure!(!mem_dc.0.is_null(), "CreateCompatibleDC failed");
            let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
            anyhow::ensure!(!bitmap.0.is_null(), "CreateCompatibleBitmap failed");
            let bitmap_obj = HGDIOBJ(bitmap.0);

            let result = (|| -> Result<RgbaImage> {
                let old = SelectObject(mem_dc, bitmap_obj);
                anyhow::ensure!(!old.0.is_null(), "SelectObject failed");
                BitBlt(mem_dc, 0, 0, width, height, screen_dc, 0, 0, SRCCOPY)
                    .context("BitBlt failed")?;

                let mut bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height, // top-down DIB
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        biSizeImage: 0,
                        biXPelsPerMeter: 0,
                        biYPelsPerMeter: 0,
                        biClrUsed: 0,
                        biClrImportant: 0,
                    },
                    bmiColors: [windows::Win32::Graphics::Gdi::RGBQUAD::default(); 1],
                };
                let mut buf = vec![0u8; (width as usize) * (height as usize) * 4];
                let lines = GetDIBits(
                    mem_dc,
                    bitmap,
                    0,
                    height as u32,
                    Some(buf.as_mut_ptr().cast()),
                    &mut bmi,
                    DIB_RGB_COLORS,
                );
                anyhow::ensure!(
                    lines == height,
                    "GetDIBits returned {lines} lines, expected {height}"
                );
                SelectObject(mem_dc, old);

                // GDI 32-bit DIB is BGRA; convert to RGBA.
                for px in buf.as_chunks_mut::<4>().0 {
                    px.swap(0, 2);
                }
                let img = RgbaImage::from_raw(width as u32, height as u32, buf)
                    .context("constructing RGBA image")?;
                let mut img = img;
                for p in img.pixels_mut() {
                    if p.0[3] == 0 {
                        *p = Rgba([p.0[0], p.0[1], p.0[2], 255]);
                    }
                }
                Ok(img)
            })();

            let _ = DeleteObject(bitmap_obj);
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            result
        }
    }
}

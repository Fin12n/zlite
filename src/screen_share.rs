//! Desktop screen capture & downscaled video frame pipeline for `requestsharescreen`.

use anyhow::{anyhow, Result};

/// Captured screen frame in BGRA8 pixel format.
#[derive(Clone)]
pub struct ScreenFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Downscale a BGRA frame using nearest-neighbor sampling so it fits within `max_width`.
pub fn downscale_bgra(src: &ScreenFrame, max_width: u32) -> ScreenFrame {
    if src.width <= max_width || max_width == 0 || src.height == 0 {
        return src.clone();
    }
    let dst_w = max_width;
    let dst_h = ((src.height as u64 * dst_w as u64) / src.width as u64).max(1) as u32;
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    for y in 0..dst_h {
        let sy = (y as u64 * src.height as u64 / dst_h as u64) as u32;
        for x in 0..dst_w {
            let sx = (x as u64 * src.width as u64 / dst_w as u64) as u32;
            let si = ((sy * src.width + sx) as usize) * 4;
            let di = ((y * dst_w + x) as usize) * 4;
            if si + 4 <= src.bgra.len() && di + 4 <= out.len() {
                out[di..di + 4].copy_from_slice(&src.bgra[si..si + 4]);
            }
        }
    }
    ScreenFrame {
        width: dst_w,
        height: dst_h,
        bgra: out,
    }
}

/// Capture the primary desktop display into a BGRA frame.
#[cfg(windows)]
pub fn capture_primary_screen_bgra() -> Result<ScreenFrame> {
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        SRCCOPY,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        if w <= 0 || h <= 0 {
            return Err(anyhow!("Invalid screen dimensions: {w}x{h}"));
        }
        let hdc_screen = GetDC(std::ptr::null_mut());
        if hdc_screen.is_null() {
            return Err(anyhow!("GetDC failed"));
        }
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        let hbm = CreateCompatibleBitmap(hdc_screen, w, h);
        let old = SelectObject(hdc_mem, hbm);
        let ok = BitBlt(hdc_mem, 0, 0, w, h, hdc_screen, 0, 0, SRCCOPY);
        if ok == 0 {
            SelectObject(hdc_mem, old);
            DeleteObject(hbm);
            DeleteDC(hdc_mem);
            ReleaseDC(std::ptr::null_mut(), hdc_screen);
            return Err(anyhow!("BitBlt failed"));
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [Default::default()],
        };

        let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
        let lines = GetDIBits(
            hdc_mem,
            hbm,
            0,
            h as u32,
            bgra.as_mut_ptr() as *mut _,
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(hdc_mem, old);
        DeleteObject(hbm);
        DeleteDC(hdc_mem);
        ReleaseDC(std::ptr::null_mut(), hdc_screen);

        if lines == 0 {
            return Err(anyhow!("GetDIBits failed"));
        }
        Ok(ScreenFrame {
            width: w as u32,
            height: h as u32,
            bgra,
        })
    }
}

#[cfg(not(windows))]
pub fn capture_primary_screen_bgra() -> Result<ScreenFrame> {
    Err(anyhow!("Screen capture is currently supported on Windows"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_bgra_preserves_aspect_ratio_and_pixel_len() {
        let src = ScreenFrame {
            width: 1920,
            height: 1080,
            bgra: vec![0xff; 1920 * 1080 * 4],
        };
        let dst = downscale_bgra(&src, 640);
        assert_eq!(dst.width, 640);
        assert_eq!(dst.height, 360);
        assert_eq!(dst.bgra.len(), 640 * 360 * 4);
    }
}

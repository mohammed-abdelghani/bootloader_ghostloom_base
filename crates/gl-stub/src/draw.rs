//! Runtime message blit (docs/18 §4, PT-1/PT-5): draws the baked 1bpp
//! window-message bitmap into the inherited framebuffer. Allocation-free,
//! bounds-checked, and any failure is surfaced to the caller — the stub
//! boots normally whether or not the message was drawn (fail-open).
//!
//! The bitmap format is the output of `message::render` (host): packed
//! rows, MSB-first, byte-aligned stride, ink = 1.

use gl_hal::stub::StubFramebuffer;
use gl_hal::{PixelFormat, Rect};

/// Blit failure (fail-open: callers only report and continue, PT-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlitError;

/// A baked bitmap view (no ownership: the bytes live in the stub image).
#[derive(Debug, Clone, Copy)]
pub struct Bitmap<'a> {
    pub width: u32,
    pub height: u32,
    pub data: &'a [u8],
}

impl<'a> Bitmap<'a> {
    /// View a baked bitmap; validates the byte length against the packed
    /// stride (any mismatch is a fail-open `Err`, never a panic).
    pub fn new(width: u32, height: u32, data: &'a [u8]) -> Option<Self> {
        let stride = width.div_ceil(8) as usize;
        if width == 0 || height == 0 || data.len() < stride * height as usize {
            return None;
        }
        Some(Self {
            width,
            height,
            data,
        })
    }

    /// Draw the bitmap with its top-left at `(x, y)`, ink as white pixels in
    /// the inherited framebuffer format. Bounded loops only (PT-6).
    // spec: 18-install §4 (message drawn into the inherited framebuffer, PT-1)
    pub fn draw(&self, fb: &mut dyn StubFramebuffer, x: u32, y: u32) -> Result<(), BlitError> {
        let info = fb.info();
        if x.checked_add(self.width).ok_or(BlitError)? > info.width
            || y.checked_add(self.height).ok_or(BlitError)? > info.height
        {
            return Err(BlitError);
        }
        let buf = fb.buffer();
        for row in 0..self.height {
            for col in 0..self.width {
                let idx = row as usize * (self.width as usize).div_ceil(8);
                let bit = (self.data[idx + (col / 8) as usize] >> (7 - (col % 8))) & 1;
                if bit == 1 {
                    write_pixel(buf, &info, x + col, y + row)?;
                }
            }
        }
        // let the board push the region out (no-op for direct panels)
        let _ = fb.flush(Rect {
            x,
            y,
            width: self.width,
            height: self.height,
        });
        Ok(())
    }
}

/// Write one white pixel in the inherited format (INV-2: pixel writes only).
fn write_pixel(buf: &mut [u8], info: &gl_hal::FbInfo, x: u32, y: u32) -> Result<(), BlitError> {
    let (bpp, bytes): (u32, [u8; 4]) = match info.format {
        PixelFormat::Xrgb8888 => (4, [0xFF, 0xFF, 0xFF, 0x00]),
        PixelFormat::Argb8888 => (4, [0x00, 0xFF, 0xFF, 0xFF]),
        PixelFormat::Bgrx8888 => (4, [0xFF, 0xFF, 0xFF, 0x00]),
        PixelFormat::Rgb565 => (2, [0xFF, 0xFF, 0x00, 0x00]),
    };
    let off = y as usize * info.stride as usize + x as usize * bpp as usize;
    if off + bpp as usize > buf.len() {
        return Err(BlitError);
    }
    buf[off..off + bpp as usize].copy_from_slice(&bytes[..bpp as usize]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Bitmap;
    use gl_hal::stub::StubFramebuffer;
    use gl_hal::{FbInfo, PixelFormat, Rect};
    use std::{vec, vec::Vec};

    struct FakeFb {
        info: FbInfo,
        buf: Vec<u8>,
    }

    impl FakeFb {
        fn new(w: u32, h: u32) -> Self {
            Self {
                info: FbInfo {
                    base: 0,
                    width: w,
                    height: h,
                    stride: w * 4,
                    format: PixelFormat::Xrgb8888,
                },
                buf: vec![0u8; (w * h * 4) as usize],
            }
        }
        fn pixel(&self, x: u32, y: u32) -> u32 {
            let off = (y * self.info.stride + x * 4) as usize;
            u32::from_le_bytes([
                self.buf[off],
                self.buf[off + 1],
                self.buf[off + 2],
                self.buf[off + 3],
            ])
        }
    }

    impl StubFramebuffer for FakeFb {
        fn info(&self) -> FbInfo {
            self.info
        }
        fn buffer(&mut self) -> &mut [u8] {
            &mut self.buf
        }
        fn flush(&mut self, _rect: Rect) -> Result<(), gl_hal::FbError> {
            Ok(())
        }
    }

    #[test]
    fn blits_1bpp_bitmap_as_white_pixels() {
        // spec: 18-install §4 (message drawn into the inherited framebuffer)
        // 2x2 "bitmap": row 0 = ##, row 1 = ..
        let bm = Bitmap::new(2, 2, &[0b1100_0000, 0]).unwrap();
        let mut fb = FakeFb::new(16, 16);
        bm.draw(&mut fb, 3, 4)
            .map_err(|_| panic!("draw failed"))
            .ok();
        assert_eq!(fb.pixel(3, 4), 0x00FF_FFFF, "ink pixel white");
        assert_eq!(fb.pixel(4, 4), 0x00FF_FFFF, "ink pixel white");
        assert_eq!(fb.pixel(3, 5), 0x0000_0000, "empty pixel untouched");
        assert_eq!(fb.pixel(5, 5), 0x0000_0000, "outside bitmap untouched");
    }

    #[test]
    fn out_of_bounds_draw_fails_open() {
        // spec: 18-install §5 PT-5 (draw failure must not stop the boot)
        let bm = Bitmap::new(4, 4, &[0xFF; 4]).unwrap();
        let mut fb = FakeFb::new(8, 8);
        assert!(bm.draw(&mut fb, 6, 6).is_err(), "clipped draw must Err");
    }

    #[test]
    fn bitmap_new_validates_length() {
        assert!(Bitmap::new(8, 4, &[0u8; 3]).is_none(), "too short");
        assert!(Bitmap::new(8, 4, &[0u8; 4]).is_some());
        assert!(Bitmap::new(0, 4, &[0u8; 4]).is_none(), "empty width");
    }
}

//! A look's picture, read once for the chat to draw: a kept PNG decoded and cut down to a size a
//! chat's cells never need more of. It is made in the chat's read (docs/design/io-layers.md), never
//! in a frame; the view (`ui::chat_picture`) only samples it. Another type of picture is drawn as
//! its caption alone, for the opener to show.
use std::{
    collections::HashMap,
    io::Cursor,
    sync::{Arc, Mutex},
};
use wsx_core::task::{pictures, store::TaskDir};

/// The longest side the pixels are kept at: a wide chat has some 300 cells, two pixels a cell high.
const KEPT_SIDE: u32 = 640;
/// The most pixels a picture may have: its decoded bytes are four a pixel.
const MOST_PIXELS: u64 = 16_000_000;
/// How many decoded pictures stay; the cache starts again past it.
const KEPT: usize = 64;

/// A picture's pixels, as RGB, and the size it was before they were cut down.
#[derive(Debug, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    /// The kept pixels: `kept.0` wide, `kept.1` high, three bytes each.
    pub kept: (u32, u32),
    pub rgb: Vec<u8>,
}

impl Bitmap {
    /// The pixel `(x, y)` of the kept ones.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * self.kept.0 + x) * 3) as usize;
        [self.rgb[at], self.rgb[at + 1], self.rgb[at + 2]]
    }
}

/// The decoded pictures by path: a picture is kept under a name that is never written again.
static KEPT_PICTURES: Mutex<Option<HashMap<String, Option<Arc<Bitmap>>>>> = Mutex::new(None);

/// The picture `name` of the task folder `dir`, decoded; none when it is not a PNG, has gone or
/// does not decode.
pub fn load(dir: &TaskDir, name: &str) -> Option<Arc<Bitmap>> {
    let path = dir.file(name).display().to_string();
    let mut kept = KEPT_PICTURES.lock().ok()?;
    let kept = kept.get_or_insert_with(HashMap::new);
    if let Some(found) = kept.get(&path) {
        return found.clone();
    }
    if kept.len() >= KEPT {
        kept.clear();
    }
    let made = pictures::read(dir, name)
        .ok()
        .filter(|(_, media)| *media == "image/png")
        .and_then(|(bytes, _)| decode(&bytes))
        .map(Arc::new);
    kept.insert(path, made.clone());
    made
}

/// A PNG's pixels as RGB (a transparent one over black), the longest side cut to `KEPT_SIDE` by the
/// mean of the pixels each kept one stands for.
pub fn decode(bytes: &[u8]) -> Option<Bitmap> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MOST_PIXELS {
        return None;
    }
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buffer).ok()?;
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    let pixel = |x: u32, y: u32| -> [u32; 3] {
        let at = (y as usize * width as usize + x as usize) * channels;
        let value = &buffer[at..at + channels];
        let (rgb, alpha) = match channels {
            1 => ([value[0]; 3], 255),
            2 => ([value[0]; 3], value[1]),
            3 => ([value[0], value[1], value[2]], 255),
            _ => ([value[0], value[1], value[2]], value[3]),
        };
        rgb.map(|part| u32::from(part) * u32::from(alpha) / 255)
    };
    let by = width.max(height).div_ceil(KEPT_SIDE);
    let kept = (width.div_ceil(by), height.div_ceil(by));
    let mut rgb = Vec::with_capacity((kept.0 * kept.1 * 3) as usize);
    for y in 0..kept.1 {
        for x in 0..kept.0 {
            let (x0, y0) = (x * by, y * by);
            let (x1, y1) = ((x0 + by).min(width), (y0 + by).min(height));
            let mut sum = [0u32; 3];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let value = pixel(sx, sy);
                    sum.iter_mut()
                        .zip(value)
                        .for_each(|(sum, part)| *sum += part);
                }
            }
            let count = (x1 - x0) * (y1 - y0);
            rgb.extend(sum.map(|sum| (sum / count) as u8));
        }
    }
    Some(Bitmap {
        width,
        height,
        kept,
        rgb,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG of `width` x `height` pixels, each `color`.
    pub(crate) fn png_of(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let pixels: Vec<u8> = (0..width * height).flat_map(|_| color).collect();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        out
    }

    /// A PNG decodes to its pixels; a large one is cut down and keeps its first size; anything
    /// else is no picture.
    #[test]
    fn a_png_decodes_and_a_large_one_is_cut_down() {
        let small = decode(&png_of(4, 2, [10, 20, 30])).unwrap();
        assert_eq!((small.width, small.height, small.kept), (4, 2, (4, 2)));
        assert_eq!(small.pixel(3, 1), [10, 20, 30]);
        let large = decode(&png_of(1300, 700, [200, 100, 0])).unwrap();
        assert_eq!((large.width, large.height), (1300, 700));
        assert_eq!(
            large.kept,
            (434, 234),
            "every third pixel in each direction"
        );
        assert_eq!(large.pixel(433, 233), [200, 100, 0]);
        assert!(decode(b"not a picture").is_none());
    }
}

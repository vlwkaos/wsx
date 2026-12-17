//! A look's picture drawn in the chat's cells: each cell is an upper half block whose colour is
//! the pixel above and whose background is the pixel below, so a cell holds two pixels. Nothing
//! here asks the terminal for graphics: a pane of wsx, whose terminal is wsxd's, has none to give,
//! and the cells keep right as the chat scrolls.
use super::text::Cell;
use crate::picture::Bitmap;
use ratatui::style::{Color, Style};
use std::{collections::HashMap, sync::Arc};

/// The decoded pictures of the chat by their path, and the most rows one takes
/// (`chat.picture_rows`).
#[derive(Clone, Copy)]
pub struct Pictures<'a> {
    pub bitmaps: &'a HashMap<String, Arc<Bitmap>>,
    pub rows: usize,
}

#[cfg(test)]
impl Pictures<'static> {
    /// No picture was read.
    pub fn none() -> Self {
        static NONE: std::sync::OnceLock<HashMap<String, Arc<Bitmap>>> = std::sync::OnceLock::new();
        Self {
            bitmaps: NONE.get_or_init(HashMap::new),
            rows: 16,
        }
    }
}

/// The cells wide and rows high a picture of `width` x `height` pixels takes in `room` cells and
/// `rows` rows: its own proportions, a cell two pixels high, never larger than the picture is.
pub fn fit(width: u32, height: u32, room: usize, rows: usize) -> (usize, usize) {
    let (width, height) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let scale = (room as f64 / width)
        .min((2 * rows.max(1)) as f64 / height)
        .min(1.0);
    let columns = ((width * scale).round() as usize).clamp(1, room.max(1));
    let pixels = ((height * scale).round() as usize).max(1);
    (columns, pixels.div_ceil(2).clamp(1, rows.max(1)))
}

/// The mean colour of the kept pixels from `x0..x1` and `y0..y1` of `bitmap`.
fn mean(bitmap: &Bitmap, x: (u32, u32), y: (u32, u32)) -> Color {
    let mut sum = [0u32; 3];
    let (x1, y1) = (x.1.max(x.0 + 1), y.1.max(y.0 + 1));
    for py in y.0..y1.min(bitmap.kept.1) {
        for px in x.0..x1.min(bitmap.kept.0) {
            let pixel = bitmap.pixel(px, py);
            sum.iter_mut()
                .zip(pixel)
                .for_each(|(sum, part)| *sum += u32::from(part));
        }
    }
    let count = (x1.min(bitmap.kept.0) - x.0).max(1) * (y1.min(bitmap.kept.1) - y.0).max(1);
    Color::Rgb(
        (sum[0] / count) as u8,
        (sum[1] / count) as u8,
        (sum[2] / count) as u8,
    )
}

/// The picture as rows of cells, at most `room` cells wide and `rows` rows high.
pub fn cells(bitmap: &Bitmap, room: usize, rows: usize) -> Vec<Vec<Cell>> {
    let (columns, high) = fit(bitmap.width, bitmap.height, room, rows);
    let (kw, kh) = bitmap.kept;
    let pixels = (high * 2) as u32;
    let at = |step: usize, count: u32, size: u32| -> (u32, u32) {
        let (from, to) = (step as u32 * size / count, (step as u32 + 1) * size / count);
        (from.min(size.saturating_sub(1)), to)
    };
    (0..high)
        .map(|row| {
            (0..columns)
                .map(|column| {
                    let x = at(column, columns as u32, kw);
                    let top = mean(bitmap, x, at(row * 2, pixels, kh));
                    let bottom = mean(bitmap, x, at(row * 2 + 1, pixels, kh));
                    (
                        '▀',
                        None,
                        Style {
                            fg: Some(top),
                            bg: Some(bottom),
                            ..Style::default()
                        },
                    )
                })
                .collect()
        })
        .collect()
}

/// The words under a picture: where it comes from, its name and its size, and what a click does.
pub fn caption(path: &str, bitmap: Option<&Bitmap>) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let size = bitmap.map_or(String::new(), |b| format!(" · {}x{}", b.width, b.height));
    format!("▎ picture {name}{size} · Enter or click opens it in the viewer")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    fn bitmap(width: u32, height: u32, color: [u8; 3]) -> Bitmap {
        Bitmap {
            width,
            height,
            kept: (width, height),
            rgb: (0..width * height).flat_map(|_| color).collect(),
        }
    }

    /// A picture keeps its proportions in the room and the rows it is given, a cell two pixels
    /// high, and is never drawn larger than it is.
    #[test]
    fn a_picture_fits_its_room_in_its_own_proportions() {
        assert_eq!(fit(1280, 800, 76, 16), (51, 16), "the rows are the limit");
        assert_eq!(fit(1280, 800, 40, 16), (40, 13), "the width is");
        assert_eq!(
            fit(20, 10, 76, 16),
            (20, 5),
            "a small picture is not enlarged"
        );
        assert_eq!(fit(100, 1, 76, 16), (76, 1));
    }

    /// Each cell holds the picture's pixel above in its colour and the one below in its
    /// background, and a picture's rows are as many as it fits.
    #[test]
    fn a_cell_holds_two_pixels() {
        let mut picture = bitmap(2, 2, [0, 0, 0]);
        picture.rgb[..3].copy_from_slice(&[255, 0, 0]);
        picture.rgb[9..].copy_from_slice(&[0, 0, 255]);
        let drawn = cells(&picture, 10, 4);
        assert_eq!((drawn.len(), drawn[0].len()), (1, 2));
        let (char, link, style) = drawn[0][0];
        assert_eq!((char, link), ('▀', None));
        assert_eq!(
            (style.fg, style.bg),
            (Some(Color::Rgb(255, 0, 0)), Some(Color::Rgb(0, 0, 0)))
        );
        let style = drawn[0][1].2;
        assert_eq!(
            (style.fg, style.bg),
            (Some(Color::Rgb(0, 0, 0)), Some(Color::Rgb(0, 0, 255)))
        );
    }

    #[test]
    fn a_caption_names_the_picture_and_its_size() {
        let picture = bitmap(4, 2, [0; 3]);
        assert_eq!(
            caption("/s/captures/l1-0.png", Some(&picture)),
            "▎ picture l1-0.png · 4x2 · Enter or click opens it in the viewer"
        );
        assert_eq!(
            caption("/s/a.png", None),
            "▎ picture a.png · Enter or click opens it in the viewer"
        );
    }
}

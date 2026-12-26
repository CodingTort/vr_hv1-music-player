//! Album art in the terminal: each cell shows two pixels, the top one as the
//! foreground of "▀" and the bottom one as its background. Needs a terminal
//! with 24-bit colour, which nearly all have (including SSH apps on phones).

use image::imageops::{self, FilterType};
use image::RgbaImage;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

/// `img` drawn `cols` cells wide and `rows` cells tall, from `cols` × `2·rows`
/// pixels. Terminal cells are about twice as tall as they are wide, so a
/// square picture looks square at `cols = 2 · rows`.
pub fn half_blocks(img: &RgbaImage, cols: u16, rows: u16) -> Vec<Line<'static>> {
    if cols == 0 || rows == 0 {
        return Vec::new();
    }
    let px = imageops::resize(img, cols as u32, rows as u32 * 2, FilterType::Triangle);
    let rgb = |x: u32, y: u32| {
        let p = px.get_pixel(x, y);
        Color::Rgb(p[0], p[1], p[2])
    };
    (0..rows as u32)
        .map(|r| {
            Line::from(
                (0..cols as u32)
                    .map(|c| Span::styled("▀", Style::default().fg(rgb(c, 2 * r)).bg(rgb(c, 2 * r + 1))))
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

/// Draws a frame of video over `at`. `drawn` keeps the colours that are on
/// the screen: a pixel that hardly changed keeps its old one, because every
/// changed cell costs 40 bytes, 30 times a second.
pub fn draw_frame(buf: &mut Buffer, at: Rect, frame: &crate::video::Frame, drawn: &mut Vec<[u8; 3]>) {
    let (cols, lines) = (at.width as usize, at.height as usize * 2);
    if drawn.len() != cols * lines {
        *drawn = vec![[0; 3]; cols * lines];
    }
    let (fw, fh) = (frame.width as usize, frame.height as usize);
    for (i, old) in drawn.iter_mut().enumerate() {
        // The frame can still have the size from before the window changed.
        let (x, y) = (i % cols * fw / cols, i / cols * fh / lines);
        let Some(&[r, g, b]) = frame.data[(y * fw + x) * 3..].first_chunk() else { return };
        if r.abs_diff(old[0]).max(g.abs_diff(old[1])).max(b.abs_diff(old[2])) > 5 {
            *old = [r, g, b];
        }
    }
    let colour = |[r, g, b]: [u8; 3]| Color::Rgb(r, g, b);
    for row in 0..at.height {
        for col in 0..at.width {
            let top = row as usize * 2 * cols + col as usize;
            if let Some(cell) = buf.cell_mut((at.x + col, at.y + row)) {
                cell.set_symbol("▀").set_fg(colour(drawn[top])).set_bg(colour(drawn[top + cols]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_and_bottom_pixels_become_foreground_and_background() {
        // Top half red, bottom half blue.
        let img = RgbaImage::from_fn(4, 4, |_, y| if y < 2 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 255, 255]) });
        let lines = half_blocks(&img, 2, 2);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].spans.len(), 2);
        assert_eq!(lines[0].spans[0].style.fg, Some(Color::Rgb(255, 0, 0)));
        assert_eq!(lines[1].spans[0].style.bg, Some(Color::Rgb(0, 0, 255)));
        assert!(half_blocks(&img, 0, 3).is_empty());
    }

    #[test]
    fn frames_fill_their_area_and_ignore_noise() {
        let frame = |c: [u8; 3]| crate::video::Frame { width: 4, height: 2, at: std::time::Duration::ZERO, data: c.repeat(8), serial: 0 };
        let (mut buf, mut drawn) = (Buffer::empty(Rect::new(0, 0, 10, 4)), Vec::new());
        let at = Rect::new(1, 1, 8, 2);
        draw_frame(&mut buf, at, &frame([200, 100, 50]), &mut drawn);
        assert_eq!(buf[(1, 1)].fg, Color::Rgb(200, 100, 50));
        assert_eq!(buf[(8, 2)].bg, Color::Rgb(200, 100, 50));
        assert_eq!(buf[(0, 0)].symbol(), " ");
        // Two shades lighter can't be seen, but would redraw everything.
        draw_frame(&mut buf, at, &frame([202, 102, 52]), &mut drawn);
        assert_eq!(buf[(1, 1)].fg, Color::Rgb(200, 100, 50));
        draw_frame(&mut buf, at, &frame([220, 100, 50]), &mut drawn);
        assert_eq!(buf[(1, 1)].fg, Color::Rgb(220, 100, 50));
    }
}

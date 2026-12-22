//! Taskbar geometry uses physical pixels throughout, including negative monitor origins.
#[cfg(windows)]
mod native;
#[cfg(windows)]
pub(super) use native::Taskbar;

/// Reserve vertical space for GDI ascenders, descenders and the outline.
fn font_pixels(size: u32, dpi: u32, height: i32) -> i32 {
    let scaled = (size.clamp(8, 32) * dpi + 48) / 96;
    (scaled as i32).min(height * 3 / 4).max(1)
}

/// Convert the GDI mask to premultiplied BGRA. Expand in separate horizontal
/// and vertical passes so row ends never bleed into the following row.
fn composite(
    pixels: &mut [u32],
    width: usize,
    radius: usize,
    ink: (u8, u8, u8),
    outline: (u8, u8, u8),
) {
    let height = pixels.len() / width;
    let mut mask = vec![0u8; pixels.len()];
    if radius > 0 {
        for (src, dst) in pixels.chunks_exact(width).zip(mask.chunks_exact_mut(width)) {
            for (x, value) in dst.iter_mut().enumerate() {
                *value = src[x.saturating_sub(radius)..=(x + radius).min(width - 1)]
                    .iter()
                    .map(|v| *v as u8)
                    .max()
                    .unwrap_or(0);
            }
        }
    }
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let a = *pixel & 255;
        let (x, y) = (i % width, i / width);
        let edge = if radius == 0 {
            0
        } else {
            let expanded = (y.saturating_sub(radius)..=(y + radius).min(height - 1))
                .map(|row| mask[row * width + x] as u32)
                .max()
                .unwrap_or(0);
            expanded * (255 - a) / 255
        };
        let channel = |c: u8, o: u8| (c as u32 * a + o as u32 * edge) / 255;
        *pixel = ((a + edge) << 24)
            | (channel(ink.0, outline.0) << 16)
            | (channel(ink.1, outline.1) << 8)
            | channel(ink.2, outline.2);
    }
}

/// Walk occupied intervals in reverse. Prefer the gap closest to the clock.
fn free_span(width: i32, dpi: u32, mut occupied: Vec<(i32, i32)>) -> Option<(i32, i32)> {
    if dpi == 0 || width <= 0 {
        return None;
    }
    let px = |dip: i32| (dip * dpi as i32 + 48) / 96;
    let gap = |left: i32, right: i32| {
        let usable = right - left - 2 * px(8);
        let len = usable.min(px(420));
        (len >= px(160)).then_some((right - px(8) - len, len))
    };
    occupied.sort_unstable_by_key(|&(_, end)| end);
    let mut edge = width;
    for (start, end) in occupied.into_iter().rev() {
        if start >= end || start >= width || end <= 0 {
            continue;
        }
        if let Some(slot) = gap(end, edge) {
            return Some(slot);
        }
        edge = edge.min(start.max(0));
    }
    gap(0, edge)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_respects_color_width_and_row_edges() {
        let mut pixels = vec![0; 35];
        pixels[14] = 255;
        composite(&mut pixels, 7, 2, (255, 255, 255), (10, 20, 30));
        assert_eq!(pixels[14], 0xffffffff);
        assert_eq!(pixels[16], 0xff0a141e);
        assert_eq!(pixels[2], 0xff0a141e);
        assert_eq!(pixels[13], 0);
        assert_eq!(pixels[17], 0);
        let mut pixels = [0, 128, 0];
        composite(&mut pixels, 3, 0, (255, 0, 0), (0, 255, 0));
        assert_eq!(pixels, [0, 0x80800000, 0]);
    }

    #[test]
    fn scale_font_without_clipping_short_taskbars() {
        assert_eq!(font_pixels(14, 96, 48), 14);
        assert_eq!(font_pixels(18, 144, 72), 27);
        assert_eq!(font_pixels(32, 96, 32), 24);
        assert_eq!(font_pixels(u32::MAX, 96, 48), 32);
    }

    #[test]
    fn tray_side_is_preferred_and_capped() {
        assert_eq!(
            free_span(1920, 96, vec![(1610, 1920), (700, 1240)]),
            Some((1248, 354))
        );
        assert_eq!(
            free_span(1920, 96, vec![(0, 300), (1700, 1920)]),
            Some((1272, 420))
        );
    }

    #[test]
    fn avoid_widgets_and_overlapping_buttons() {
        assert_eq!(
            free_span(
                1200,
                96,
                vec![(0, 150), (520, 1080), (900, 1150), (1060, 1200)]
            ),
            Some((158, 354))
        );
        assert_eq!(
            free_span(1200, 96, vec![(-15, 1190), (300, 400), (1150, 1300)]),
            None
        );
    }

    #[test]
    fn leave_space_for_argus_beside_the_tray() {
        // 125% scaling, 470 physical pixels of readings, 10 px safety margin.
        let mut occupied = vec![(0, 680), (1770, 1920), (1300, 1765)];
        assert_eq!(free_span(1920, 120, occupied.clone()), Some((765, 525)));
        // A wider button group forces the lyrics to the other side of Start.
        occupied[0] = (500, 1200);
        assert_eq!(free_span(1920, 120, occupied.clone()), Some((10, 480)));
        occupied.push((0, 480));
        assert_eq!(free_span(1920, 120, occupied), None);
    }

    #[test]
    fn minimum_includes_scaled_margins() {
        assert_eq!(free_span(800, 144, vec![(0, 300), (563, 800)]), None);
        assert_eq!(
            free_span(800, 144, vec![(0, 300), (564, 800)]),
            Some((312, 240))
        );
    }
}

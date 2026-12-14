//! The Sweepline mark: an orange rounded tile with one unbroken white
//! "sweep" stroke drawing an S, ending in a four-point spark.
//! The same geometry is painted in the title bar and rasterized for the
//! window/taskbar icon, so both always match.
//!
//! Coordinates are in a 120 × 120 design grid (the same grid as the logo
//! sheet) and scaled to the target size.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Shape, Stroke};

const GRID: f32 = 120.0;
/// Sweep Orange.
const TILE: [u8; 3] = [0xff, 0x6c, 0x37];
/// Tile corner radius in grid units.
const TILE_RADIUS: f32 = 28.0;

/// The S, as cubic Bézier segments (start, control 1, control 2, end).
const S_CURVE: [[(f32, f32); 4]; 6] = [
    [(82.0, 38.0), (76.0, 29.0), (67.0, 26.0), (58.0, 26.0)],
    [(58.0, 26.0), (46.0, 26.0), (38.0, 33.0), (38.0, 42.0)],
    [(38.0, 42.0), (38.0, 52.0), (48.0, 56.0), (60.0, 60.0)],
    [(60.0, 60.0), (72.0, 64.0), (82.0, 68.0), (82.0, 78.0)],
    [(82.0, 78.0), (82.0, 88.0), (72.0, 94.0), (60.0, 94.0)],
    [(60.0, 94.0), (50.0, 94.0), (41.0, 90.0), (36.0, 84.0)],
];

/// Spark: centre and radius in grid units, and how thin its arms are
/// (inner radius = radius * WAIST).
const SPARK: (f32, f32, f32) = (94.0, 22.0, 12.0);
const WAIST: f32 = 0.29;

/// Stroke width in grid units: a little heavier at small sizes so the S
/// still reads at 16–32 px.
fn stroke_width(size_px: f32) -> f32 {
    if size_px >= 48.0 {
        12.0
    } else if size_px >= 24.0 {
        14.0
    } else {
        16.0
    }
}

/// The S sampled into a polyline, in grid units.
fn s_polyline() -> Vec<(f32, f32)> {
    const STEPS: usize = 16;
    let mut pts = vec![S_CURVE[0][0]];
    for seg in S_CURVE {
        let [p0, p1, p2, p3] = seg;
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            pts.push((
                a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
                a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
            ));
        }
    }
    pts
}

fn spark_points(c: Pos2, r: f32) -> [Pos2; 8] {
    let i = r * WAIST;
    [
        Pos2::new(c.x, c.y - r),
        Pos2::new(c.x + i, c.y - i),
        Pos2::new(c.x + r, c.y),
        Pos2::new(c.x + i, c.y + i),
        Pos2::new(c.x, c.y + r),
        Pos2::new(c.x - i, c.y + i),
        Pos2::new(c.x - r, c.y),
        Pos2::new(c.x - i, c.y - i),
    ]
}

/// Paint the logo into `rect` (should be square).
pub fn paint(painter: &egui::Painter, rect: Rect) {
    let s = rect.width();
    let k = s / GRID;
    let at = |(x, y): (f32, f32)| Pos2::new(rect.min.x + x * k, rect.min.y + y * k);

    let tile = Color32::from_rgb(TILE[0], TILE[1], TILE[2]);
    painter.rect_filled(rect, CornerRadius::same((TILE_RADIUS * k).round() as u8), tile);

    // The sweep: a thick polyline with round caps.
    let w = stroke_width(s) * k;
    let pts: Vec<Pos2> = s_polyline().into_iter().map(at).collect();
    painter.add(Shape::line(pts.clone(), Stroke::new(w, Color32::WHITE)));
    painter.circle_filled(pts[0], w / 2.0, Color32::WHITE);
    painter.circle_filled(*pts.last().unwrap(), w / 2.0, Color32::WHITE);

    // The spark: each arm a convex kite (centre, inner, tip, inner).
    let c = at((SPARK.0, SPARK.1));
    let p = spark_points(c, SPARK.2 * k);
    for a in 0..4 {
        let tip = p[a * 2];
        let l = p[(a * 2 + 7) % 8];
        let r = p[a * 2 + 1];
        painter.add(Shape::convex_polygon(vec![c, l, tip, r], Color32::WHITE, Stroke::NONE));
    }
}

// ---------------------------------------------------------------- raster

/// Inside the rounded tile? (grid units)
fn in_tile(x: f32, y: f32) -> bool {
    let h = GRID / 2.0;
    let qx = (x - h).abs() - (h - TILE_RADIUS);
    let qy = (y - h).abs() - (h - TILE_RADIUS);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) <= TILE_RADIUS
}

fn dist_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

fn in_spark(x: f32, y: f32) -> bool {
    let (cx, cy, r) = SPARK;
    let dx = (x - cx).abs() / r;
    let dy = (y - cy).abs() / r;
    // Same kite as `paint`: below the line from the tip (1,0) to the waist
    // (WAIST,WAIST), mirrored into all octants.
    let (a, b) = if dx >= dy { (dx, dy) } else { (dy, dx) };
    a <= 1.0 && b <= WAIST * (1.0 - a) / (1.0 - WAIST)
}

/// RGBA pixels for the window and taskbar icon.
pub fn icon_data() -> egui::IconData {
    const SIZE: u32 = 128;
    egui::IconData { rgba: icon_rgba(SIZE), width: SIZE, height: SIZE }
}

/// Rasterize the mark at `size` × `size` (straight RGBA, row-major).
pub fn icon_rgba(size: u32) -> Vec<u8> {
    const SS: u32 = 4; // supersampling per axis
    let half_w = stroke_width(size as f32) / 2.0;
    let line = s_polyline();
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut tile, mut white) = (0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) / size as f32 * GRID;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) / size as f32 * GRID;
                    if in_tile(x, y) {
                        tile += 1;
                        let on_s = line.windows(2).any(|s| dist_to_segment((x, y), s[0], s[1]) <= half_w);
                        if on_s || in_spark(x, y) {
                            white += 1;
                        }
                    }
                }
            }
            let n = (SS * SS) as f32;
            let w = if tile > 0 { white as f32 / tile as f32 } else { 0.0 };
            for c in TILE {
                rgba.push((c as f32 * (1.0 - w) + 255.0 * w).round() as u8);
            }
            rgba.push((tile as f32 / n * 255.0).round() as u8);
        }
    }
    rgba
}

/// Encode a Windows .ico holding the mark at the usual icon sizes, each as a
/// 32-bit BGRA bitmap. Used to (re)generate `assets/sweepline.ico`, which
/// build.rs embeds in the exe for Explorer, the Start menu and search.
#[cfg(test)]
pub fn ico_bytes() -> Vec<u8> {
    const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let images: Vec<Vec<u8>> = SIZES
        .iter()
        .map(|&s| {
            let rgba = icon_rgba(s);
            let mask_row = ((s + 31) / 32 * 4) as usize; // 1-bit AND mask, rows padded to 4 bytes
            let mut b = Vec::new();
            // BITMAPINFOHEADER (height covers colour + mask).
            for v in [40u32, s, s * 2] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            b.extend_from_slice(&1u16.to_le_bytes());
            b.extend_from_slice(&32u16.to_le_bytes());
            for _ in 0..6 {
                b.extend_from_slice(&0u32.to_le_bytes());
            }
            for y in (0..s).rev() {
                for x in 0..s {
                    let i = ((y * s + x) * 4) as usize;
                    b.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
                }
            }
            b.resize(b.len() + mask_row * s as usize, 0);
            b
        })
        .collect();

    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * SIZES.len() as u32;
    for (s, img) in SIZES.iter().zip(&images) {
        let dim = if *s >= 256 { 0 } else { *s as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        out.extend_from_slice(&img);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_transparent_corners_white_sweep_and_orange_tile() {
        let icon = icon_data();
        let px = |gx: f32, gy: f32| {
            let x = (gx / GRID * icon.width as f32) as u32;
            let y = (gy / GRID * icon.height as f32) as u32;
            let i = ((y * icon.width + x) * 4) as usize;
            [icon.rgba[i], icon.rgba[i + 1], icon.rgba[i + 2], icon.rgba[i + 3]]
        };
        assert_eq!(px(0.0, 0.0)[3], 0, "corner is transparent");
        assert_eq!(px(60.0, 60.0), [255, 255, 255, 255], "middle of the S is white");
        assert_eq!(px(94.0, 22.0), [255, 255, 255, 255], "spark centre is white");
        assert_eq!(px(18.0, 72.0), [TILE[0], TILE[1], TILE[2], 255], "tile is Sweep Orange");
    }

    /// The committed assets/sweepline.ico must match the current mark.
    /// After changing the logo, regenerate it with
    /// `UPDATE_ICON=1 cargo test logo` and commit the new file.
    #[test]
    fn embedded_ico_is_up_to_date() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/sweepline.ico");
        let fresh = ico_bytes();
        if std::env::var_os("UPDATE_ICON").is_some() {
            std::fs::write(path, &fresh).expect("write icon");
        }
        let on_disk = std::fs::read(path).expect("assets/sweepline.ico exists");
        assert!(on_disk == fresh, "assets/sweepline.ico is stale: run UPDATE_ICON=1 cargo test logo");
    }
}

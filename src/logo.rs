//! The Sweepline mark: an orange rounded tile with a white four-point
//! sparkle (a "freshly cleaned" glint) and a small companion sparkle.
//! The same geometry is painted in the header and rasterized for the
//! window/taskbar icon, so both always match.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Shape, Stroke};

const TOP: [u8; 3] = [0xff, 0x7a, 0x45];
const BOTTOM: [u8; 3] = [0xe8, 0x4a, 0x22];

/// Sparkles as (centre x, centre y, radius) in unit-square coordinates.
const SPARKLES: [(f32, f32, f32); 2] = [(0.45, 0.55, 0.31), (0.75, 0.27, 0.13)];
/// How thin the sparkle arms are (inner radius = radius * WAIST).
const WAIST: f32 = 0.22;

fn sparkle_points(c: Pos2, r: f32) -> [Pos2; 8] {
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
    let top = Color32::from_rgb(TOP[0], TOP[1], TOP[2]);
    let bottom = Color32::from_rgb(BOTTOM[0], BOTTOM[1], BOTTOM[2]);
    let radius = (s * 0.26) as u8;
    // Rounded tile: bottom colour underneath, top colour on the upper half,
    // and a gradient band across the middle to blend them.
    painter.rect_filled(rect, CornerRadius::same(radius), bottom);
    let top_half = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.center().y));
    painter.rect_filled(top_half, CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 }, top);
    let mid = Rect::from_center_size(rect.center(), egui::vec2(s, s * 0.34));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(mid.left_top(), top);
    mesh.colored_vertex(mid.right_top(), top);
    mesh.colored_vertex(mid.right_bottom(), bottom);
    mesh.colored_vertex(mid.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));

    for (x, y, r) in SPARKLES {
        let c = Pos2::new(rect.min.x + x * s, rect.min.y + y * s);
        let p = sparkle_points(c, r * s);
        // Draw each arm as a convex kite (centre, inner, tip, inner).
        for k in 0..4 {
            let tip = p[k * 2];
            let a = p[(k * 2 + 7) % 8];
            let b = p[k * 2 + 1];
            painter.add(Shape::convex_polygon(vec![c, a, tip, b], Color32::WHITE, Stroke::NONE));
        }
    }
}

// ---------------------------------------------------------------- raster

fn in_rounded_square(x: f32, y: f32, radius: f32) -> bool {
    // Unit square [0,1]² with rounded corners.
    let qx = (x - 0.5).abs() - (0.5 - radius);
    let qy = (y - 0.5).abs() - (0.5 - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) <= radius
}

fn in_sparkle(x: f32, y: f32) -> bool {
    SPARKLES.iter().any(|&(cx, cy, r)| {
        let dx = (x - cx).abs() / r;
        let dy = (y - cy).abs() / r;
        // Same kite shape as `paint`: inside if below the line from the tip
        // (1,0) to the waist (WAIST,WAIST), mirrored into all octants.
        let (a, b) = if dx >= dy { (dx, dy) } else { (dy, dx) };
        a <= 1.0 && b <= WAIST * (1.0 - a) / (1.0 - WAIST)
    })
}

/// RGBA pixels for the window and taskbar icon.
pub fn icon_data() -> egui::IconData {
    const SIZE: u32 = 128;
    const SS: u32 = 4; // supersampling per axis
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for py in 0..SIZE {
        for px in 0..SIZE {
            let (mut tile, mut white) = (0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) / SIZE as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) / SIZE as f32;
                    if in_rounded_square(x, y, 0.24) {
                        tile += 1;
                        if in_sparkle(x, y) {
                            white += 1;
                        }
                    }
                }
            }
            let n = (SS * SS) as f32;
            let t = py as f32 / SIZE as f32;
            let base: [f32; 3] = [0, 1, 2].map(|i| TOP[i] as f32 * (1.0 - t) + BOTTOM[i] as f32 * t);
            let w = if tile > 0 { white as f32 / tile as f32 } else { 0.0 };
            for c in base {
                rgba.push((c * (1.0 - w) + 255.0 * w).round() as u8);
            }
            rgba.push((tile as f32 / n * 255.0).round() as u8);
        }
    }
    egui::IconData { rgba, width: SIZE, height: SIZE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_transparent_corners_and_white_sparkle() {
        let icon = icon_data();
        let px = |x: u32, y: u32| {
            let i = ((y * icon.width + x) * 4) as usize;
            &icon.rgba[i..i + 4]
        };
        assert_eq!(px(0, 0)[3], 0, "corner is transparent");
        let c = px((0.45 * 128.0) as u32, (0.55 * 128.0) as u32);
        assert!(c[0] > 240 && c[1] > 240 && c[2] > 240 && c[3] == 255, "sparkle centre is white");
    }
}

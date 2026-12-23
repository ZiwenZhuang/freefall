//! Painter helpers shared by the components and the companion: the Drop
//! outline, gradient fills of convex polygons, soft shadows, arcs.

use eframe::egui::{
    Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2,
    epaint::{CornerRadius, PathShape, PathStroke, RectShape},
    pos2, vec2,
};
use std::f32::consts::PI;

/// The Drop outline in a 28×28 box (`DropShape`): tip (3,3) → (18.43,7.34) →
/// arc centre (16,16) r9 the long way round → (7.34,18.43) → close.
/// Points are in box units (0..28), y down.
pub fn drop_unit_points() -> Vec<Pos2> {
    let mut pts = vec![pos2(3.0, 3.0), pos2(18.43, 7.34)];
    let a0 = (7.34f32 - 16.0).atan2(18.43 - 16.0);
    let mut a1 = (18.43f32 - 16.0).atan2(7.34 - 16.0);
    if a1 < a0 {
        a1 += 2.0 * PI;
    }
    let n = 40;
    for i in 1..=n {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        pts.push(pos2(16.0 + 9.0 * a.cos(), 16.0 + 9.0 * a.sin()));
    }
    pts
}

/// Drop points placed in `rect` (scaled by rect.width()/28).
pub fn drop_points(rect: Rect) -> Vec<Pos2> {
    let k = rect.width() / 28.0;
    drop_unit_points().into_iter().map(|p| rect.min + p.to_vec2() * k).collect()
}

/// Transform points: scale and rotate (degrees, clockwise on screen) about `pivot`, then translate.
pub fn transform(points: &[Pos2], pivot: Pos2, scale: f32, rot_deg: f32, offset: Vec2) -> Vec<Pos2> {
    let (s, c) = (rot_deg.to_radians()).sin_cos();
    points
        .iter()
        .map(|p| {
            let d = (*p - pivot) * scale;
            pivot + vec2(d.x * c - d.y * s, d.x * s + d.y * c) + offset
        })
        .collect()
}

/// Colour at `t` (0..1) along evenly spaced gradient stops.
pub fn lerp_stops(stops: &[Color32], t: f32) -> Color32 {
    if stops.len() == 1 {
        return stops[0];
    }
    let t = t.clamp(0.0, 1.0) * (stops.len() - 1) as f32;
    let i = (t.floor() as usize).min(stops.len() - 2);
    let f = t - i as f32;
    lerp_color(stops[i], stops[i + 1], f)
}

/// Linear interpolation in unmultiplied sRGB (close to SwiftUI's gradients).
pub fn lerp_color(a: Color32, b: Color32, f: f32) -> Color32 {
    let a = a.to_srgba_unmultiplied();
    let b = b.to_srgba_unmultiplied();
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round() as u8;
    Color32::from_rgba_unmultiplied(m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]), m(a[3], b[3]))
}

/// Fill a convex polygon with a linear gradient from `from` to `to`.
/// Edges get a 1 px feathered rim so the result is anti-aliased.
pub fn gradient_convex(points: &[Pos2], stops: &[Color32], from: Pos2, to: Pos2) -> Mesh {
    let dir = to - from;
    let len2 = dir.length_sq().max(1e-6);
    let color_at = |p: Pos2| lerp_stops(stops, (p - from).dot(dir) / len2);
    let mut mesh = Mesh::default();
    let n = points.len();
    if n < 3 {
        return mesh;
    }
    let centroid = points.iter().fold(Vec2::ZERO, |a, p| a + p.to_vec2()) / n as f32;
    let c = centroid.to_pos2();
    // inner ring (inset 0.5) and outer feather ring (outset 0.5)
    let ci = mesh.vertices.len() as u32;
    mesh.colored_vertex(c, color_at(c));
    for p in points {
        let d = (*p - c).normalized();
        let inner = *p - d * 0.5;
        let outer = *p + d * 0.5;
        mesh.colored_vertex(inner, color_at(inner));
        mesh.colored_vertex(outer, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        let (ii, io) = (ci + 1 + 2 * i, ci + 2 + 2 * i);
        let (ji, jo) = (ci + 1 + 2 * j, ci + 2 + 2 * j);
        mesh.add_triangle(ci, ii, ji);
        mesh.add_triangle(ii, io, jo);
        mesh.add_triangle(ii, jo, ji);
    }
    mesh
}

/// Fill a convex polygon with one colour (anti-aliased).
pub fn fill_convex(painter: &Painter, points: Vec<Pos2>, color: Color32) {
    painter.add(Shape::Path(PathShape::convex_polygon(points, color, Stroke::NONE)));
}

/// Closed outline stroke.
pub fn stroke_closed(painter: &Painter, points: Vec<Pos2>, stroke: Stroke) {
    painter.add(Shape::Path(PathShape::closed_line(points, stroke)));
}

/// A soft drop shadow for a convex shape: blurred approximation by stacking
/// growing translucent copies (SwiftUI `.shadow(color, radius, y)`).
pub fn soft_shadow_convex(painter: &Painter, points: &[Pos2], color: Color32, radius: f32, y: f32) {
    if radius <= 0.0 || color.a() == 0 {
        return;
    }
    let n = points.len().max(1) as f32;
    let c = points.iter().fold(Vec2::ZERO, |a, p| a + p.to_vec2()) / n;
    let steps = 6;
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    for i in 0..steps {
        let f = (i as f32 + 0.5) / steps as f32;
        let grow = radius * (f - 0.35);
        let alpha = a as f32 / steps as f32 * (1.15 - f);
        let pts: Vec<Pos2> = points
            .iter()
            .map(|p| {
                let d = (*p - c.to_pos2()).normalized();
                *p + d * grow + vec2(0.0, y)
            })
            .collect();
        fill_convex(painter, pts, Color32::from_rgba_unmultiplied(r, g, b, alpha.max(0.0) as u8));
    }
}

/// Rounded rectangle with egui's blurred shadow (SwiftUI `.shadow`).
pub fn shadow_rect(painter: &Painter, rect: Rect, radius: f32, color: Color32, blur: f32, y: f32) {
    let shadow = eframe::egui::epaint::Shadow {
        offset: [0, y.round() as i8],
        blur: (blur * 2.0).round().min(255.0) as u8,
        spread: 0,
        color,
    };
    painter.add(shadow.as_shape(rect, CornerRadius::same(radius.round() as u8)));
}

pub fn rrect(painter: &Painter, rect: Rect, radius: f32, fill: Color32, stroke: Stroke) {
    painter.add(RectShape::new(
        rect,
        CornerRadius::same(radius.round().min(255.0) as u8),
        fill,
        stroke,
        eframe::egui::StrokeKind::Inside,
    ));
}

/// Vertical gradient rounded rect (e.g. PrimaryButton canopyHi → canopy).
pub fn vgradient_rrect(painter: &Painter, rect: Rect, radius: f32, top: Color32, bottom: Color32) {
    let pts = rounded_rect_points(rect, radius, 6);
    painter.add(gradient_convex(&pts, &[top, bottom], rect.center_top(), rect.center_bottom()));
}

/// Gradient over a full rect with any number of stops (top → bottom).
pub fn vgradient_rect(painter: &Painter, rect: Rect, stops: &[Color32]) {
    let mut mesh = Mesh::default();
    let n = stops.len();
    for (i, c) in stops.iter().enumerate() {
        let y = rect.top() + rect.height() * i as f32 / (n - 1) as f32;
        mesh.colored_vertex(pos2(rect.left(), y), *c);
        mesh.colored_vertex(pos2(rect.right(), y), *c);
        if i > 0 {
            let b = (i as u32 - 1) * 2;
            mesh.add_triangle(b, b + 1, b + 2);
            mesh.add_triangle(b + 1, b + 3, b + 2);
        }
    }
    painter.add(mesh);
}

pub fn rounded_rect_points(rect: Rect, r: f32, seg: usize) -> Vec<Pos2> {
    let r = r.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let mut pts = Vec::new();
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -PI / 2.0),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), PI / 2.0),
        (pos2(rect.left() + r, rect.top() + r), PI),
    ];
    for (c, a0) in corners {
        for i in 0..=seg {
            let a = a0 + PI / 2.0 * i as f32 / seg as f32;
            pts.push(c + vec2(a.cos(), a.sin()) * r);
        }
    }
    pts
}

/// Arc polyline, angles in radians (0 = +x, clockwise on screen since y is down).
pub fn arc_points(center: Pos2, r: f32, a0: f32, a1: f32, seg: usize) -> Vec<Pos2> {
    (0..=seg)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / seg as f32;
            center + vec2(a.cos(), a.sin()) * r
        })
        .collect()
}

pub fn polyline(painter: &Painter, pts: Vec<Pos2>, width: f32, color: Color32) {
    painter.add(Shape::Path(PathShape::line(pts, PathStroke::new(width, color))));
}

/// Ellipse polygon rotated by `rot` radians.
pub fn ellipse_points(center: Pos2, rx: f32, ry: f32, rot: f32, seg: usize) -> Vec<Pos2> {
    let (s, c) = rot.sin_cos();
    (0..seg)
        .map(|i| {
            let a = 2.0 * PI * i as f32 / seg as f32;
            let (x, y) = (rx * a.cos(), ry * a.sin());
            center + vec2(x * c - y * s, x * s + y * c)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_starts_at_tip_and_ends_at_second_tangent() {
        let p = drop_unit_points();
        assert_eq!(p[0], pos2(3.0, 3.0));
        let last = *p.last().unwrap();
        assert!((last.x - 7.34).abs() < 0.05 && (last.y - 18.43).abs() < 0.05, "{last:?}");
        // the long way round passes the bottom-right of the circle
        assert!(p.iter().any(|q| q.x > 24.9));
        assert!(p.iter().any(|q| q.y > 24.9));
    }

    #[test]
    fn stops_interpolate() {
        let c = lerp_stops(&[Color32::BLACK, Color32::WHITE], 0.5);
        assert!((c.r() as i32 - 128).abs() <= 1);
    }
}

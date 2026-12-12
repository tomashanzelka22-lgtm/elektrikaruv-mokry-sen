//! Čistá matematika plátna: mřížka a převody svět <-> obrazovka.
//! Obrazovka = origin + svět * zoom, kde origin = levý horní roh plátna + posun (pan).

use eframe::egui::{Pos2, Vec2};

/// Krok mřížky ve světových jednotkách.
pub const GRID: f32 = 20.0;
pub const ZOOM_MIN: f32 = 0.25;
pub const ZOOM_MAX: f32 = 4.0;

pub fn snap(v: f32, grid: f32) -> f32 {
    (v / grid).round() * grid
}

pub fn snap_pos(p: [f32; 2]) -> [f32; 2] {
    [snap(p[0], GRID), snap(p[1], GRID)]
}

pub fn world_to_screen(w: [f32; 2], origin: Vec2, zoom: f32) -> Pos2 {
    Pos2::new(w[0] * zoom + origin.x, w[1] * zoom + origin.y)
}

pub fn screen_to_world(s: Pos2, origin: Vec2, zoom: f32) -> [f32; 2] {
    [(s.x - origin.x) / zoom, (s.y - origin.y) / zoom]
}

/// Zoom kolem kurzoru. `cursor_rel` = poloha kurzoru vůči levému hornímu rohu plátna.
/// Vrací nový (pan, zoom); bod světa pod kurzorem zůstane na místě.
pub fn zoom_at(pan: Vec2, zoom: f32, cursor_rel: Vec2, factor: f32) -> (Vec2, f32) {
    let new_zoom = (zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
    let world = (cursor_rel - pan) / zoom;
    (cursor_rel - world * new_zoom, new_zoom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_rounds_to_grid() {
        assert_eq!(snap(9.0, 20.0), 0.0);
        assert_eq!(snap(11.0, 20.0), 20.0);
        assert_eq!(snap(-31.0, 20.0), -40.0);
        assert_eq!(snap_pos([41.0, 59.0]), [40.0, 60.0]);
    }

    #[test]
    fn transform_roundtrip() {
        let origin = Vec2::new(120.0, 80.0);
        for zoom in [0.25, 1.0, 2.5] {
            let s = world_to_screen([37.0, -14.0], origin, zoom);
            let w = screen_to_world(s, origin, zoom);
            assert!((w[0] - 37.0).abs() < 1e-3 && (w[1] + 14.0).abs() < 1e-3);
        }
    }

    #[test]
    fn zoom_keeps_cursor_point() {
        let pan = Vec2::new(40.0, 40.0);
        let cursor = Vec2::new(300.0, 200.0);
        let (p2, z2) = zoom_at(pan, 1.0, cursor, 1.5);
        assert!((z2 - 1.5).abs() < 1e-6);
        let before = screen_to_world(Pos2::new(300.0, 200.0), pan, 1.0);
        let after = screen_to_world(Pos2::new(300.0, 200.0), p2, z2);
        assert!((before[0] - after[0]).abs() < 1e-3 && (before[1] - after[1]).abs() < 1e-3);
    }

    #[test]
    fn zoom_is_clamped() {
        let (_, z) = zoom_at(Vec2::ZERO, 3.9, Vec2::ZERO, 10.0);
        assert_eq!(z, ZOOM_MAX);
        let (_, z) = zoom_at(Vec2::ZERO, 0.3, Vec2::ZERO, 0.01);
        assert_eq!(z, ZOOM_MIN);
    }
}

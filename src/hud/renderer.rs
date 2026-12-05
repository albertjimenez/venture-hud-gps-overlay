///////////////////////////////////////////////////////////////////////////////
//  renderer.rs  —  Dashcam HUD  ·  Gran Turismo × Cyberpunk 2077
//
//  Layout on a transparent canvas:
//
//  ┌────────────────────────────────────────────────────────────────────────┐
//  │ [G-FORCE RADAR]        [COMPASS BAR]              [GPS TAG]           │
//  │  top-left               top-center                 top-right          │
//  │                                                                        │
//  │ [SPEEDOMETER]                                     [MINI-MAP]          │
//  │  bottom-left                                       bottom-right       │
//  └────────────────────────────────────────────────────────────────────────┘
//
//  Every widget:
//    • Chamfered dark-glass panel with a vertical gradient + scanlines
//    • Corner brackets in NEON_CYAN with a soft outer halo
//    • Multi-pass glow on all active elements
//
//  All geometry is expressed in "2160p design units" and multiplied by a
//  UI scale factor derived from the canvas height, so the HUD looks
//  identical at 1080p, 1440p or 4K.
///////////////////////////////////////////////////////////////////////////////

use image::{Rgba, RgbaImage};
use imageproc::drawing::{
    draw_antialiased_line_segment_mut, draw_filled_circle_mut, draw_hollow_circle_mut,
};
use imageproc::pixelops::interpolate as aa_interp;
use std::f64::consts::PI;

use crate::hud::elements::HudElements;
use crate::telemetry::vantrue_frames::{AccelerometerFrame, TelemetryFrame};

// ═══════════════════════════════════════════════════════════════════════════════
// PALETTE
// ═══════════════════════════════════════════════════════════════════════════════
const BG_PANEL_TOP: Rgba<u8> = Rgba([10, 22, 44, 214]);
const BG_PANEL_BOT: Rgba<u8> = Rgba([4, 10, 24, 188]);
const NEON_CYAN: Rgba<u8> = Rgba([0, 230, 255, 255]);
const NEON_CYAN_DIM: Rgba<u8> = Rgba([0, 110, 145, 155]);
const NEON_CYAN_GLOW: Rgba<u8> = Rgba([0, 200, 255, 40]);
const NEON_ORANGE: Rgba<u8> = Rgba([255, 148, 0, 255]);
const NEON_RED: Rgba<u8> = Rgba([255, 28, 55, 255]);
const NEON_GREEN: Rgba<u8> = Rgba([0, 255, 120, 255]);
const NEON_YELLOW: Rgba<u8> = Rgba([255, 232, 0, 255]);
const WHITE: Rgba<u8> = Rgba([218, 234, 255, 255]);
const GREY: Rgba<u8> = Rgba([78, 94, 118, 200]);
const DARK_GREY: Rgba<u8> = Rgba([18, 26, 44, 255]);
const SCANLINE: Rgba<u8> = Rgba([0, 10, 28, 26]);

/// Design resolution: every constant below is authored for this height and
/// scaled by `ui_scale()` for other canvas sizes.
const DESIGN_HEIGHT: f64 = 2160.0;

// ═══════════════════════════════════════════════════════════════════════════════
// SCALING HELPERS
// ═══════════════════════════════════════════════════════════════════════════════

/// UI scale factor: 1.0 at 2160p, 0.5 at 1080p, clamped to sane bounds.
#[inline]
pub fn ui_scale(height: u32) -> f64 {
    (height as f64 / DESIGN_HEIGHT).clamp(0.35, 2.0)
}

/// Scale a design-unit value (signed) to canvas pixels.
#[inline]
fn sc(v: f64, s: f64) -> i32 {
    (v * s).round() as i32
}

/// Scale a design-unit value (unsigned) to canvas pixels, min 1.
#[inline]
fn scu(v: u32, s: f64) -> u32 {
    ((v as f64) * s).round().max(1.0) as u32
}

/// Scale a bitmap-font size, min 1.
#[inline]
fn fs(v: u32, s: f64) -> u32 {
    scu(v, s)
}

// ═══════════════════════════════════════════════════════════════════════════════
// LOW-LEVEL DRAWING PRIMITIVES
// ═══════════════════════════════════════════════════════════════════════════════

#[inline(always)]
fn safe_put(img: &mut RgbaImage, x: u32, y: u32, c: Rgba<u8>) {
    if x < img.width() && y < img.height() {
        img.put_pixel(x, y, c);
    }
}

#[inline(always)]
fn alpha_blend(dst: Rgba<u8>, src: Rgba<u8>) -> Rgba<u8> {
    let a = src[3] as u32;
    if a == 0 {
        return dst;
    }
    if a == 255 {
        return src;
    }
    let ia = 255 - a;
    let oa = (a + dst[3] as u32 * ia / 255).min(255) as u8;
    Rgba([
        ((src[0] as u32 * a + dst[0] as u32 * ia) / 255) as u8,
        ((src[1] as u32 * a + dst[1] as u32 * ia) / 255) as u8,
        ((src[2] as u32 * a + dst[2] as u32 * ia) / 255) as u8,
        oa,
    ])
}

#[inline(always)]
fn bput(img: &mut RgbaImage, x: u32, y: u32, c: Rgba<u8>) {
    if x < img.width() && y < img.height() {
        let d = *img.get_pixel(x, y);
        img.put_pixel(x, y, alpha_blend(d, c));
    }
}

/// Put a pixel from signed coordinates, skipping anything off-canvas.
/// (Casting a negative f64/i32 straight to u32 would saturate to 0 and
/// smear pixels onto the left/top edge of the canvas.)
#[inline(always)]
fn bput_i(img: &mut RgbaImage, x: i32, y: i32, c: Rgba<u8>) {
    if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
        let d = *img.get_pixel(x as u32, y as u32);
        img.put_pixel(x as u32, y as u32, alpha_blend(d, c));
    }
}

fn fill_rect(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, c: Rgba<u8>) {
    let x1 = (x + w).min(img.width());
    let y1 = (y + h).min(img.height());
    for dy in y..y1 {
        for dx in x..x1 {
            bput(img, dx, dy, c);
        }
    }
}

fn line(img: &mut RgbaImage, x0: i32, y0: i32, x1: i32, y1: i32, c: Rgba<u8>) {
    draw_antialiased_line_segment_mut(img, (x0, y0), (x1, y1), c, aa_interp);
}

/// Anti-aliased line with a soft radial glow halo
fn glow_line(img: &mut RgbaImage, x0: i32, y0: i32, x1: i32, y1: i32, c: Rgba<u8>, glow_r: i32) {
    for r in 1..=glow_r {
        let a = ((c[3] as i32) / (r * 2 + 1)).clamp(0, 255) as u8;
        let gc = Rgba([c[0], c[1], c[2], a]);
        for off in [-r, r] {
            draw_antialiased_line_segment_mut(img, (x0 + off, y0), (x1 + off, y1), gc, aa_interp);
            draw_antialiased_line_segment_mut(img, (x0, y0 + off), (x1, y1 + off), gc, aa_interp);
        }
    }
    draw_antialiased_line_segment_mut(img, (x0, y0), (x1, y1), c, aa_interp);
}

fn glow_circle(img: &mut RgbaImage, cx: i32, cy: i32, r: i32, c: Rgba<u8>) {
    for dr in [-3i32, -2, -1, 0, 1, 2, 3] {
        let a = (c[3] as i32 - dr.unsigned_abs() as i32 * 45).clamp(0, 255) as u8;
        draw_hollow_circle_mut(img, (cx, cy), (r + dr).max(1), Rgba([c[0], c[1], c[2], a]));
    }
}

fn glow_dot(img: &mut RgbaImage, cx: i32, cy: i32, r: i32, c: Rgba<u8>) {
    draw_filled_circle_mut(img, (cx, cy), r + 6, Rgba([c[0], c[1], c[2], 25]));
    draw_filled_circle_mut(img, (cx, cy), r + 4, Rgba([c[0], c[1], c[2], 55]));
    draw_filled_circle_mut(img, (cx, cy), r + 2, Rgba([c[0], c[1], c[2], 100]));
    draw_filled_circle_mut(img, (cx, cy), r, c);
}

// ═══════════════════════════════════════════════════════════════════════════════
// BITMAP FONT  (5 × 9 px per glyph, scaled with `scale`)
// ═══════════════════════════════════════════════════════════════════════════════
const FONT_W: u32 = 5;
const FONT_H: u32 = 9;

fn char_bm(ch: char) -> [u8; 9] {
    match ch {
        '0' => [
            0b01110, 0b10001, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b10100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b10010, 0b11111, 0b00010, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b00010, 0b01100,
        ],
        '.' => [0, 0, 0, 0, 0, 0, 0, 0b01100, 0b01100],
        ':' => [0, 0b01100, 0b01100, 0, 0, 0b01100, 0b01100, 0, 0],
        '-' => [0, 0, 0, 0, 0b11111, 0, 0, 0, 0],
        '+' => [0, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0, 0, 0],
        '/' => [0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0, 0, 0, 0],
        ' ' => [0; 9],
        // ── Uppercase ──────────────────────────────────────────────────────
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b10001, 0b10001, 0b01111,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b11000, 0b10100, 0b10010, 0b10001, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10101, 0b10011, 0b10001, 0b01111,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b11000, 0b10100, 0b10010, 0b10001, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b01010, 0b01010, 0b00100, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010, 0b01010, 0b01010,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b01010, 0b10001, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        // ── Lowercase ──────────────────────────────────────────────────────
        'h' => [
            0b10000, 0b10000, 0b10110, 0b11001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001,
        ],
        'k' => [
            0b10000, 0b10000, 0b10010, 0b10100, 0b11000, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'm' => [
            0, 0, 0b11010, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001, 0b10001,
        ],
        _ => [
            0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11111,
        ],
    }
}

pub fn draw_text(img: &mut RgbaImage, text: &str, x: u32, y: u32, scale: u32, color: Rgba<u8>) {
    let cw = (FONT_W + 1) * scale;
    for (i, ch) in text.chars().enumerate() {
        let bm = char_bm(ch);
        let cx = x + i as u32 * cw;
        for (row, &bits) in bm.iter().enumerate() {
            for col in 0..FONT_W {
                if bits & (1 << (FONT_W - 1 - col)) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            safe_put(
                                img,
                                cx + col * scale + sx,
                                y + row as u32 * scale + sy,
                                color,
                            );
                        }
                    }
                }
            }
        }
    }
}

fn tw(text: &str, scale: u32) -> u32 {
    text.chars().count() as u32 * (FONT_W + 1) * scale
}
fn th(scale: u32) -> u32 {
    FONT_H * scale
}

fn draw_text_c(img: &mut RgbaImage, text: &str, cx: u32, y: u32, scale: u32, color: Rgba<u8>) {
    draw_text(
        img,
        text,
        cx.saturating_sub(tw(text, scale) / 2),
        y,
        scale,
        color,
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// PANEL FRAME  (chamfered glass + gradient + scanlines + corner brackets)
// ═══════════════════════════════════════════════════════════════════════════════

/// Chamfer size in design units.
const CHAMFER: f64 = 12.0;

/// Trace the chamfered rectangle outline as a single closed path.
fn chamfer_path(x: i32, y: i32, w: u32, h: u32, c: i32) -> [(i32, i32); 8] {
    let x1 = x + w as i32 - 1;
    let y1 = y + h as i32 - 1;
    [
        (x + c, y),
        (x1 - c, y),
        (x1, y + c),
        (x1, y1 - c),
        (x1 - c, y1),
        (x + c, y1),
        (x, y1 - c),
        (x, y + c),
    ]
}

fn corner_bracket(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, len: u32, c: Rgba<u8>) {
    let r = x + w.saturating_sub(1);
    let b = y + h.saturating_sub(1);
    for i in 0..len {
        bput(img, x + i, y, c);
        bput(img, x, y + i, c);
        bput(img, r - i, y, c);
        bput(img, r, y + i, c);
        bput(img, x + i, b, c);
        bput(img, x, b - i, c);
        bput(img, r - i, b, c);
        bput(img, r, b - i, c);
    }
    // accent pixel at exact corners
    for dy in 0..2 {
        for dx in 0..2 {
            bput(img, x + dx, y + dy, c);
            bput(img, r - dx, y + dy, c);
            bput(img, x + dx, b - dy, c);
            bput(img, r - dx, b - dy, c);
        }
    }
}

/// Outer glow border around the bracket (1-pixel halo of NEON_CYAN_GLOW)
fn bracket_glow(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, len: u32) {
    // just draw a slightly-larger bracket with glow colour
    if x >= 2 && y >= 2 {
        corner_bracket(img, x - 2, y - 2, w + 4, h + 4, len, NEON_CYAN_GLOW);
        corner_bracket(img, x - 1, y - 1, w + 2, h + 2, len, NEON_CYAN_GLOW);
    }
}

fn draw_panel(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, label: &str, s: f64) {
    let cham = sc(CHAMFER, s).max(2) as u32;

    // Horizontal inset of row `dy` so the glass keeps its chamfered shape.
    let inset = |dy: u32| -> u32 {
        if dy < cham {
            cham - dy
        } else if dy >= h.saturating_sub(cham) {
            cham.saturating_sub(h - 1 - dy)
        } else {
            0
        }
    };

    // Glass fill with a subtle vertical gradient (lighter at the top)
    for dy in 0..h {
        let f = dy as f64 / h.max(1) as f64;
        let c = Rgba([
            (BG_PANEL_TOP[0] as f64 + (BG_PANEL_BOT[0] as f64 - BG_PANEL_TOP[0] as f64) * f) as u8,
            (BG_PANEL_TOP[1] as f64 + (BG_PANEL_BOT[1] as f64 - BG_PANEL_TOP[1] as f64) * f) as u8,
            (BG_PANEL_TOP[2] as f64 + (BG_PANEL_BOT[2] as f64 - BG_PANEL_TOP[2] as f64) * f) as u8,
            (BG_PANEL_TOP[3] as f64 + (BG_PANEL_BOT[3] as f64 - BG_PANEL_TOP[3] as f64) * f) as u8,
        ]);
        let ins = inset(dy);
        fill_rect(img, x + ins, y + dy, w - ins * 2, 1, c);
    }

    // CRT scanlines every 4 rows (clipped to the chamfered shape)
    let mut row = y + 2;
    while row < y + h {
        let ins = inset(row - y);
        for dx in ins..w.saturating_sub(ins) {
            bput(img, x + dx, row, SCANLINE);
        }
        row += 4;
    }

    // Chamfered outline + top accent
    let pts = chamfer_path(x as i32, y as i32, w, h, sc(CHAMFER, s));
    for i in 0..8 {
        let (ax, ay) = pts[i];
        let (bx, by) = pts[(i + 1) % 8];
        let c = if i == 0 || i == 1 {
            NEON_CYAN_DIM
        } else {
            Rgba([0, 60, 96, 120])
        };
        line(img, ax, ay, bx, by, c);
    }

    bracket_glow(img, x, y, w, h, sc(24.0, s).max(6) as u32);
    corner_bracket(img, x, y, w, h, sc(24.0, s).max(6) as u32, NEON_CYAN);

    if !label.is_empty() {
        draw_text(
            img,
            label,
            x + sc(6.0, s).max(2) as u32,
            y + sc(6.0, s).max(2) as u32,
            1,
            NEON_CYAN_DIM,
        );
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// SPEEDOMETER
// ═══════════════════════════════════════════════════════════════════════════════

/// Draw a segmented arc: the track is made of small dash-segments, not a
/// continuous line — gives a more digital / game-like look.
pub fn draw_speedometer(
    img: &mut RgbaImage,
    speed_kmh: f64,
    max_speed: f64,
    cx: i32,
    cy: i32,
    radius: i32,
    s: f64,
) {
    let pad = sc(34.0, s);
    let px = (cx - radius - pad).max(0) as u32;
    let py = (cy - radius - pad).max(0) as u32;
    let pw = (radius * 2 + pad * 2) as u32;
    let ph = (radius * 2 + pad * 2) as u32;

    draw_panel(img, px, py, pw, ph, "SPEED", s);

    // Angular extents: 270° sweep, starting at 135° (bottom-left)
    let a0 = PI * 0.75;
    let sweep = PI * 1.5; // 270°

    let t = (speed_kmh / max_speed).clamp(0.0, 1.0);
    let redline_t = 0.82; // redline starts at 82% of max

    // ── Segmented background track ──
    let n_segs = 60i32; // 60 segments = one per 4.5°
    let seg_gap_deg = 2.0f64;
    for s_i in 0..n_segs {
        let frac = s_i as f64 / n_segs as f64;
        let angle = a0 + sweep * frac;
        let gap_r = (seg_gap_deg / 2.0).to_radians();
        let a_from = angle + gap_r;
        let a_to = a0 + sweep * ((s_i + 1) as f64 / n_segs as f64) - gap_r;

        let seg_color = if frac >= redline_t {
            Rgba([60, 10, 18, 140]) // redline zone background: dark red
        } else {
            Rgba([18, 26, 48, 160]) // normal zone background: dark blue
        };

        draw_arc_segment(
            img,
            cx,
            cy,
            radius - sc(12.0, s),
            radius + sc(2.0, s),
            a_from,
            a_to,
            seg_color,
        );
    }

    // ── Filled active segments ──
    let active_segs = (t * n_segs as f64) as i32;
    for s_i in 0..active_segs.min(n_segs) {
        let frac = s_i as f64 / n_segs as f64;
        let angle = a0 + sweep * frac;
        let gap_r = (seg_gap_deg / 2.0).to_radians();
        let a_from = angle + gap_r;
        let a_to = a0 + sweep * ((s_i + 1) as f64 / n_segs as f64) - gap_r;

        let seg_color = arc_color(frac);
        // outer glow
        let gc = Rgba([seg_color[0], seg_color[1], seg_color[2], 60]);
        draw_arc_segment(
            img,
            cx,
            cy,
            radius - sc(18.0, s),
            radius + sc(8.0, s),
            a_from,
            a_to,
            gc,
        );
        // main segment
        draw_arc_segment(
            img,
            cx,
            cy,
            radius - sc(12.0, s),
            radius + sc(2.0, s),
            a_from,
            a_to,
            seg_color,
        );
    }

    // ── Redline zone highlight (even when not active) ──
    let rl_from = (redline_t * n_segs as f64) as i32;
    for s_i in rl_from..n_segs {
        let frac = s_i as f64 / n_segs as f64;
        let angle = a0 + sweep * frac;
        let gap_r = (seg_gap_deg / 2.0).to_radians();
        let a_from = angle + gap_r;
        let a_to = a0 + sweep * ((s_i + 1) as f64 / n_segs as f64) - gap_r;
        // subtle redline dim marker
        draw_arc_segment(
            img,
            cx,
            cy,
            radius + sc(4.0, s),
            radius + sc(10.0, s),
            a_from,
            a_to,
            Rgba([120, 18, 30, 120]),
        );
    }

    // ── Tick marks ──
    for tick in 0..=10i32 {
        let frac = tick as f64 / 10.0;
        let angle = a0 + sweep * frac;
        let major = tick % 2 == 0;
        let inner = radius - if major { sc(30.0, s) } else { sc(18.0, s) };
        let outer = radius + sc(2.0, s);
        let x0 = (cx as f64 + inner as f64 * angle.cos()) as i32;
        let y0 = (cy as f64 + inner as f64 * angle.sin()) as i32;
        let x1 = (cx as f64 + outer as f64 * angle.cos()) as i32;
        let y1 = (cy as f64 + outer as f64 * angle.sin()) as i32;

        let tc = if frac >= redline_t {
            NEON_RED
        } else if major {
            WHITE
        } else {
            GREY
        };
        glow_line(img, x0, y0, x1, y1, tc, if major { sc(2.0, s) } else { 1 });

        if major {
            let v = (max_speed * frac).round() as u32;
            let lbl = v.to_string();
            let fsz = fs(1, s);
            let lx = (cx as f64 + (inner - sc(16.0, s)) as f64 * angle.cos()) as i32
                - tw(&lbl, fsz) as i32 / 2;
            let ly = (cy as f64 + (inner - sc(16.0, s)) as f64 * angle.sin()) as i32
                - th(fsz) as i32 / 2;
            draw_text(
                img,
                &lbl,
                lx.max(0) as u32,
                ly.max(0) as u32,
                fsz,
                if frac >= redline_t {
                    Rgba([200, 50, 60, 200])
                } else {
                    GREY
                },
            );
        }
    }

    // ── Needle ──
    let needle_angle = a0 + sweep * t;
    let tip_x = (cx as f64 + (radius - sc(24.0, s)) as f64 * needle_angle.cos()) as i32;
    let tip_y = (cy as f64 + (radius - sc(24.0, s)) as f64 * needle_angle.sin()) as i32;
    let base_x = (cx as f64 - sc(32.0, s) as f64 * needle_angle.cos()) as i32;
    let base_y = (cy as f64 - sc(32.0, s) as f64 * needle_angle.sin()) as i32;
    let nc = arc_color(t);
    glow_line(img, base_x, base_y, tip_x, tip_y, nc, sc(7.0, s));
    line(img, base_x, base_y, tip_x, tip_y, WHITE);

    // Hub
    draw_filled_circle_mut(img, (cx, cy), sc(18.0, s).max(2), DARK_GREY);
    glow_circle(img, cx, cy, sc(16.0, s).max(2), nc);
    draw_filled_circle_mut(img, (cx, cy), sc(8.0, s).max(1), WHITE);
    draw_filled_circle_mut(img, (cx, cy), sc(4.0, s).max(1), DARK_GREY);

    // ── Large digital speed readout ──
    let spd_str = format!("{:3.0}", speed_kmh);
    let ns = fs(5, s);
    let nx = cx as u32 - tw(&spd_str, ns) / 2;
    let ny = (cy + sc((radius / 3 + 10) as f64, s)) as u32;
    // shadow
    draw_text(img, &spd_str, nx + 2, ny + 2, ns, Rgba([0, 0, 0, 170]));
    // glow
    draw_text(
        img,
        &spd_str,
        nx.saturating_sub(1),
        ny.saturating_sub(1),
        ns,
        Rgba([nc[0], nc[1], nc[2], 70]),
    );
    draw_text(
        img,
        &spd_str,
        nx + 1,
        ny + 1,
        ns,
        Rgba([nc[0], nc[1], nc[2], 70]),
    );
    // core
    draw_text(img, &spd_str, nx, ny, ns, WHITE);

    // unit
    draw_text_c(
        img,
        "km/h",
        cx as u32,
        ny + th(ns) + sc(6.0, s).max(2) as u32,
        fs(2, s),
        GREY,
    );

    // ── Bottom linear progress bar ──
    let bx = px + sc(20.0, s).max(4) as u32;
    let by = py + ph - sc(26.0, s).max(8) as u32;
    let bw = pw - sc(40.0, s).max(8) as u32;
    let bh = sc(8.0, s).max(2) as u32;
    fill_rect(img, bx, by, bw, bh, Rgba([10, 16, 34, 200]));
    let fw = (t * bw as f64) as u32;
    if fw > 0 {
        fill_rect(img, bx, by, fw, bh, nc);
    }
    // inner glow above bar
    if fw > 0 {
        fill_rect(
            img,
            bx,
            by.saturating_sub(1),
            fw,
            1,
            Rgba([nc[0], nc[1], nc[2], 80]),
        );
    }
    corner_bracket(
        img,
        bx.saturating_sub(3),
        by.saturating_sub(3),
        bw + 6,
        bh + 6,
        5,
        NEON_CYAN_DIM,
    );
}

/// Draw a filled arc sector between two angles as individual pixel dots.
/// Fills all radii from r_inner to r_outer.
#[allow(clippy::too_many_arguments)] // low-level primitive: geometry + colour
fn draw_arc_segment(
    img: &mut RgbaImage,
    cx: i32,
    cy: i32,
    r_inner: i32,
    r_outer: i32,
    a_from: f64,
    a_to: f64,
    color: Rgba<u8>,
) {
    // Step in degrees that guarantees ~1px spacing at outer radius
    let steps = ((r_outer as f64 * (a_to - a_from).abs()) as i32).max(4);
    for s in 0..=steps {
        let angle = a_from + (a_to - a_from) * s as f64 / steps as f64;
        for r in r_inner..=r_outer {
            let x = cx as f64 + r as f64 * angle.cos();
            let y = cy as f64 + r as f64 * angle.sin();
            bput_i(img, x as i32, y as i32, color);
        }
    }
}

fn arc_color(t: f64) -> Rgba<u8> {
    let t = t.clamp(0.0, 1.0);
    if t < 0.4 {
        // cyan → teal-green
        let u = t / 0.4;
        Rgba([0, (230.0 - 30.0 * u) as u8, (255.0 - 140.0 * u) as u8, 245])
    } else if t < 0.75 {
        // green → yellow
        let u = (t - 0.4) / 0.35;
        Rgba([(255.0 * u) as u8, (200.0 + 30.0 * (1.0 - u)) as u8, 0, 245])
    } else {
        // yellow → red, intensifying
        let u = (t - 0.75) / 0.25;
        Rgba([255, (230.0 * (1.0 - u)) as u8, 0, 255])
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// G-FORCE RADAR
// ═══════════════════════════════════════════════════════════════════════════════

pub fn draw_gforce(
    img: &mut RgbaImage,
    accel: &AccelerometerFrame,
    cx: i32,
    cy: i32,
    radius: i32,
    history: &[(f32, f32)],
    s: f64,
) {
    let pad = sc(30.0, s);
    let px = (cx - radius - pad).max(0) as u32;
    let py = (cy - radius - pad).max(0) as u32;
    let pw = (radius * 2 + pad * 2) as u32;
    let ph = (radius * 2 + pad * 2 + sc(38.0, s)) as u32;

    draw_panel(img, px, py, pw, ph, "G-FORCE", s);

    // ── Concentric rings with gradient shading ──
    for (i, &rr) in [radius / 3, 2 * radius / 3, radius].iter().enumerate() {
        let a = [70u8, 100, 135][i];
        glow_circle(img, cx, cy, rr, Rgba([0, 80, 130, a]));
        let lbl = ["0.3", "0.6", "1.0"][i];
        draw_text(
            img,
            lbl,
            (cx + rr + sc(3.0, s)) as u32,
            (cy - 4) as u32,
            1,
            Rgba([0, 75, 115, 140]),
        );
    }

    // Diagonal guide lines (45° cross)
    for angle_deg in [0, 45, 90, 135] {
        let angle = (angle_deg as f64).to_radians();
        let x0 = (cx as f64 - radius as f64 * angle.cos()) as i32;
        let y0 = (cy as f64 - radius as f64 * angle.sin()) as i32;
        let x1 = (cx as f64 + radius as f64 * angle.cos()) as i32;
        let y1 = (cy as f64 + radius as f64 * angle.sin()) as i32;
        draw_antialiased_line_segment_mut(
            img,
            (x0, y0),
            (x1, y1),
            Rgba([15, 40, 70, 100]),
            aa_interp,
        );
    }

    // Axis labels
    draw_text(
        img,
        "LAT",
        (cx + radius + sc(4.0, s)) as u32,
        (cy - 4) as u32,
        1,
        GREY,
    );
    draw_text(
        img,
        "LONG",
        (cx - 8) as u32,
        (cy - radius - sc(14.0, s)) as u32,
        1,
        GREY,
    );

    // ── History trail — older samples fade out ──
    for (idx, &(hx, hy)) in history.iter().enumerate() {
        let dx = cx + (hx.clamp(-1.0, 1.0) as f64 * radius as f64) as i32;
        let dy = cy - (hy.clamp(-1.0, 1.0) as f64 * radius as f64) as i32;
        let alpha = (25 + idx * 6).min(160) as u8;
        let mag = (hx * hx + hy * hy).sqrt() as f64;
        let hc = gforce_color(mag);
        bput_i(img, dx, dy, Rgba([hc[0], hc[1], hc[2], alpha]));
        // tiny glow
        for off in [-1i32, 0, 1] {
            bput_i(img, dx + off, dy, Rgba([hc[0], hc[1], hc[2], alpha / 4]));
            bput_i(img, dx, dy + off, Rgba([hc[0], hc[1], hc[2], alpha / 4]));
        }
    }

    // ── Current G vector ──
    let gx = cx + (accel.x.clamp(-1.0, 1.0) as f64 * radius as f64) as i32;
    let gy = cy - (accel.y.clamp(-1.0, 1.0) as f64 * radius as f64) as i32;
    let g_mag = ((accel.x * accel.x + accel.y * accel.y) as f64).sqrt();
    let dc = gforce_color(g_mag.clamp(0.0, 1.5));

    // Tail
    draw_antialiased_line_segment_mut(
        img,
        (cx, cy),
        (gx, gy),
        Rgba([dc[0], dc[1], dc[2], 180]),
        aa_interp,
    );

    // Glowing dot
    glow_dot(img, gx, gy, sc(8.0, s).max(2), dc);
    draw_filled_circle_mut(img, (gx, gy), sc(3.0, s).max(1), WHITE);

    // Center cross
    draw_hollow_circle_mut(img, (cx, cy), sc(5.0, s).max(2), GREY);
    draw_filled_circle_mut(img, (cx, cy), sc(2.0, s).max(1), GREY);

    // G magnitude readout
    let g_str = format!("{:.2}G", g_mag);
    draw_text_c(
        img,
        &g_str,
        cx as u32,
        (cy + radius + sc(8.0, s)) as u32,
        fs(2, s),
        dc,
    );

    // ── Z-axis bar ──
    let bx = px + sc(14.0, s).max(4) as u32;
    let by = py + ph - sc(20.0, s).max(8) as u32;
    let bw = pw - sc(28.0, s).max(8) as u32;
    let bh = sc(8.0, s).max(2) as u32;
    let z_n = ((accel.z.clamp(-1.0, 1.0) + 1.0) / 2.0) as f64;
    let z_fw = (z_n * bw as f64) as u32;
    fill_rect(img, bx, by, bw, bh, Rgba([10, 16, 34, 200]));
    if z_fw > 0 {
        fill_rect(img, bx, by, z_fw, bh, NEON_CYAN);
    }
    draw_text(img, "Z", bx + bw + sc(5.0, s).max(2) as u32, by, 1, GREY);
    corner_bracket(
        img,
        bx.saturating_sub(3),
        by.saturating_sub(3),
        bw + 6,
        bh + 6,
        5,
        NEON_CYAN_DIM,
    );
}

fn gforce_color(mag: f64) -> Rgba<u8> {
    if mag < 0.3 {
        NEON_GREEN
    } else if mag < 0.6 {
        NEON_YELLOW
    } else if mag < 1.0 {
        NEON_ORANGE
    } else {
        NEON_RED
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// COMPASS BAR  (top-center)
// ═══════════════════════════════════════════════════════════════════════════════

pub fn draw_compass(img: &mut RgbaImage, heading: f64, speed: f64, timestamp: &str, s: f64) {
    let wi = img.width();
    let bw = scu(720, s);
    let bh = scu(72, s);
    let bx = wi / 2 - bw / 2;
    let by = scu(24, s);

    draw_panel(img, bx, by, bw, bh, "", s);

    // Dim gradient vignette on left/right edges
    let vig = scu(60, s);
    for dx in 0..vig {
        let a = ((vig - dx) as f64 / vig as f64 * 120.0) as u8;
        for dy in 0..bh {
            bput(img, bx + dx, by + dy, Rgba([4, 10, 24, a]));
            bput(img, bx + bw - 1 - dx, by + dy, Rgba([4, 10, 24, a]));
        }
    }

    let deg_visible = 70.0f64;
    let px_per_deg = bw as f64 / deg_visible;
    let center_x = (bx + bw / 2) as f64;

    // Heading badge geometry — computed up front so cardinal labels that
    // would be hidden underneath it can be skipped.
    let hdg_str = format!("{:03.0}", heading);
    let hfs = fs(3, s);
    let hw = tw(&hdg_str, hfs) + scu(14, s);
    let hx = (bx + bw / 2).saturating_sub(hw / 2);

    for deg in -80i32..=80 {
        let abs_deg = ((heading as i32 + deg).rem_euclid(360)) as u32;
        let px = center_x + deg as f64 * px_per_deg;
        if px < (bx + 4) as f64 || px >= (bx + bw - 4) as f64 {
            continue;
        }
        let pxi = px as u32;

        let is_cardinal = abs_deg.is_multiple_of(45);
        let is_major = abs_deg.is_multiple_of(10);
        let is_minor = abs_deg.is_multiple_of(5);

        let tick_h = if is_cardinal {
            scu(18, s)
        } else if is_major {
            scu(10, s)
        } else if is_minor {
            scu(6, s)
        } else {
            scu(3, s)
        };
        let tick_y = by + bh - tick_h - scu(4, s);
        let tc = if is_cardinal {
            NEON_CYAN
        } else if is_major {
            WHITE
        } else {
            GREY
        };

        // Draw tick with a thin glow
        for dy in 0..tick_h {
            bput(img, pxi, tick_y + dy, tc);
        }
        if is_cardinal || is_major {
            bput(
                img,
                pxi.saturating_sub(1),
                tick_y,
                Rgba([tc[0], tc[1], tc[2], 60]),
            );
            bput(img, pxi + 1, tick_y, Rgba([tc[0], tc[1], tc[2], 60]));
        }

        if is_cardinal {
            let label = match abs_deg {
                0 => "N",
                45 => "NE",
                90 => "E",
                135 => "SE",
                180 => "S",
                225 => "SW",
                270 => "W",
                315 => "NW",
                _ => "",
            };
            let under_badge = pxi >= hx.saturating_sub(4) && pxi <= hx + hw + 4;
            if !label.is_empty() && !under_badge {
                let lc = if label == "N" {
                    NEON_ORANGE
                } else if label == "S" {
                    NEON_RED
                } else {
                    WHITE
                };
                draw_text_c(img, label, pxi, by + scu(6, s), fs(2, s), lc);
            }
        } else if is_major {
            let lbl = format!("{:03}", abs_deg);
            draw_text_c(
                img,
                &lbl,
                pxi,
                by + bh - scu(24, s),
                1,
                Rgba([55, 75, 100, 170]),
            );
        }
    }

    // ── Centre indicator triangle ──
    let tri_x = bx + bw / 2;
    let tri_y = by + bh - scu(3, s);
    let tri_h = scu(12, s);
    for i in 0..tri_h {
        for j in 0..i {
            bput(img, tri_x.saturating_sub(j), tri_y - i, NEON_CYAN);
            bput(img, tri_x + j, tri_y - i, NEON_CYAN);
        }
    }
    // glow on triangle
    for i in 0..tri_h {
        for j in 0..i {
            bput(img, tri_x.saturating_sub(j + 1), tri_y - i, NEON_CYAN_GLOW);
            bput(img, tri_x + j + 1, tri_y - i, NEON_CYAN_GLOW);
        }
    }

    // ── Heading badge (dark pill + big text) ──
    let hh = th(hfs) + scu(8, s);
    let hy = by + scu(5, s);
    fill_rect(img, hx, hy, hw, hh, Rgba([0, 18, 38, 220]));
    corner_bracket(img, hx, hy, hw, hh, 6, NEON_CYAN);
    draw_text_c(img, &hdg_str, tri_x, hy + scu(4, s), hfs, NEON_CYAN);

    // ── Speed readout — left ──
    let spd_str = format!("{:3.0}", speed);
    let sfs = fs(2, s);
    draw_text(
        img,
        &spd_str,
        bx + scu(12, s),
        by + bh / 2 - th(sfs) - scu(2, s),
        sfs,
        WHITE,
    );
    draw_text(
        img,
        "km/h",
        bx + scu(12, s),
        by + bh / 2 + scu(6, s),
        1,
        GREY,
    );

    // ── Timestamp — right ──
    let ts = if timestamp.len() > 8 {
        &timestamp[timestamp.len() - 8..]
    } else {
        timestamp
    };
    if !ts.is_empty() {
        let tsw = tw(ts, 1);
        draw_text(
            img,
            ts,
            bx + bw - tsw - scu(12, s),
            by + bh / 2 - scu(4, s),
            1,
            GREY,
        );
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// GPS TAG  (top-right)
// ═══════════════════════════════════════════════════════════════════════════════

pub fn draw_gps_tag(img: &mut RgbaImage, lat: f64, lon: f64, s: f64) {
    let wi = img.width();
    let tw_ = scu(310, s);
    let th_ = scu(72, s);
    let margin = scu(26, s);
    let tx = wi - tw_ - margin;
    let ty = scu(24, s);

    draw_panel(img, tx, ty, tw_, th_, "GPS", s);

    let lat_str = format!("{:.6}", lat);
    let lon_str = format!("{:.6}", lon);

    // Labels in dim cyan, values in white
    draw_text(
        img,
        "LAT",
        tx + scu(8, s),
        ty + scu(13, s),
        1,
        NEON_CYAN_DIM,
    );
    draw_text(
        img,
        &lat_str,
        tx + scu(38, s),
        ty + scu(11, s),
        fs(2, s),
        WHITE,
    );

    draw_text(
        img,
        "LON",
        tx + scu(8, s),
        ty + scu(38, s),
        1,
        NEON_CYAN_DIM,
    );
    draw_text(
        img,
        &lon_str,
        tx + scu(38, s),
        ty + scu(36, s),
        fs(2, s),
        WHITE,
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// MINI-MAP
// ═══════════════════════════════════════════════════════════════════════════════

/// Pre-baked bounding box cache — computed once, reused every frame.
/// Avoids scanning all telemetry on every render call.
pub struct MinimapCache {
    pub lat_min: f64,
    pub lat_max: f64,
    pub lon_min: f64,
    pub lon_max: f64,
    pub size: u32,
    pub margin: u32,
}

impl MinimapCache {
    pub fn build(all_frames: &[TelemetryFrame], size: u32, margin: u32) -> Self {
        let lat_min = all_frames
            .iter()
            .filter_map(|f| f.gps.as_ref().map(|g| g.latitude))
            .fold(f64::INFINITY, f64::min);
        let lat_max = all_frames
            .iter()
            .filter_map(|f| f.gps.as_ref().map(|g| g.latitude))
            .fold(f64::NEG_INFINITY, f64::max);
        let lon_min = all_frames
            .iter()
            .filter_map(|f| f.gps.as_ref().map(|g| g.longitude))
            .fold(f64::INFINITY, f64::min);
        let lon_max = all_frames
            .iter()
            .filter_map(|f| f.gps.as_ref().map(|g| g.longitude))
            .fold(f64::NEG_INFINITY, f64::max);
        Self {
            lat_min,
            lat_max,
            lon_min,
            lon_max,
            size,
            margin,
        }
    }
}

pub fn draw_minimap(img: &mut RgbaImage, all_frames: &[TelemetryFrame], cache: &MinimapCache) {
    if all_frames.len() < 2 {
        return;
    }

    let size = cache.size;
    let margin = cache.margin;
    let s = ui_scale(img.height());
    let ox = img.width() - size - margin;
    let oy = img.height() - size - margin;

    draw_panel(img, ox, oy, size, size, "MAP", s);

    let pad = scu(20, s);
    let inner = size - pad * 2;

    // Aspect-correct equirectangular projection: one degree of longitude is
    // `cos(latitude)` times shorter than one degree of latitude, so scale the
    // longitude axis by cos(mid-lat) and letterbox the route inside the square.
    let mid_lat = (cache.lat_min + cache.lat_max) / 2.0;
    let k = (mid_lat.to_radians().cos()).clamp(0.05, 1.0);
    let lat_range = (cache.lat_max - cache.lat_min).max(1e-9);
    let lon_range = (cache.lon_max - cache.lon_min).max(1e-9) * k;
    let fit = inner as f64 / lat_range.max(lon_range);
    let off_x = (inner as f64 - lon_range * fit) / 2.0;
    let off_y = (inner as f64 - lat_range * fit) / 2.0;

    let to_px = |lon: f64, lat: f64| -> (i32, i32) {
        let x = ox + pad + off_x as u32 + ((lon - cache.lon_min) * k * fit) as u32;
        let y = oy + pad + off_y as u32 + ((cache.lat_max - lat) * fit) as u32;
        (x as i32, y as i32)
    };

    // Full route (very dim — static, pre-drawn in frame 0)
    for win in all_frames.windows(2) {
        if let (Some(ga), Some(gb)) = (&win[0].gps, &win[1].gps) {
            let (x0, y0) = to_px(ga.longitude, ga.latitude);
            let (x1, y1) = to_px(gb.longitude, gb.latitude);
            draw_antialiased_line_segment_mut(
                img,
                (x0, y0),
                (x1, y1),
                Rgba([25, 44, 75, 130]),
                aa_interp,
            );
        }
    }

    // Recent trail — last 50 telemetry steps, fading cyan
    let trail: Vec<_> = all_frames.iter().rev().take(50).collect();
    for (idx, win) in trail.windows(2).enumerate() {
        let (a, b) = (win[1], win[0]);
        if let (Some(ga), Some(gb)) = (&a.gps, &b.gps) {
            let (x0, y0) = to_px(ga.longitude, ga.latitude);
            let (x1, y1) = to_px(gb.longitude, gb.latitude);
            let alpha = (220u32.saturating_sub(idx as u32 * 4)).max(35) as u8;
            draw_antialiased_line_segment_mut(
                img,
                (x0, y0),
                (x1, y1),
                Rgba([0, 200, 255, alpha]),
                aa_interp,
            );
            let ga2 = alpha / 5;
            for off in [-1i32, 1] {
                draw_antialiased_line_segment_mut(
                    img,
                    (x0 + off, y0),
                    (x1 + off, y1),
                    Rgba([0, 200, 255, ga2]),
                    aa_interp,
                );
                draw_antialiased_line_segment_mut(
                    img,
                    (x0, y0 + off),
                    (x1, y1 + off),
                    Rgba([0, 200, 255, ga2]),
                    aa_interp,
                );
            }
        }
    }

    // Current position
    if let Some(gps) = all_frames.last().and_then(|f| f.gps.as_ref()) {
        let (dx, dy) = to_px(gps.longitude, gps.latitude);
        glow_dot(img, dx, dy, 6, NEON_CYAN);
        draw_filled_circle_mut(img, (dx, dy), 2, WHITE);
        if let Some(h) = gps.heading {
            let angle = h.to_radians() - PI / 2.0;
            let ax = (dx as f64 + 16.0 * angle.cos()) as i32;
            let ay = (dy as f64 + 16.0 * angle.sin()) as i32;
            glow_line(img, dx, dy, ax, ay, NEON_YELLOW, 2);
        }
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// FULL HUD COMPOSITOR
// ═══════════════════════════════════════════════════════════════════════════════

pub fn draw_hud(
    img: &mut RgbaImage,
    frame: &TelemetryFrame,
    all_frames: &[TelemetryFrame],
    max_speed: f64,
    g_history: &[(f32, f32)],
    minimap_cache: &MinimapCache,
    elements: HudElements,
) {
    let h = img.height();
    let s = ui_scale(h);

    if elements.speedometer {
        let r = sc(195.0, s);
        let cx = r + sc(36.0, s);
        let cy = h as i32 - r - sc(36.0, s);
        if let Some(gps) = &frame.gps {
            draw_speedometer(img, gps.speed.unwrap_or(0.0), max_speed, cx, cy, r, s);
        }
    }

    if elements.gforce {
        let r = sc(130.0, s);
        let cx = r + sc(36.0, s);
        let cy = r + sc(36.0, s);
        if let Some(accel) = &frame.accel {
            draw_gforce(img, accel, cx, cy, r, g_history, s);
        }
    }

    if let Some(gps) = &frame.gps
        && elements.compass
    {
        draw_compass(
            img,
            gps.heading.unwrap_or(0.0),
            gps.speed.unwrap_or(0.0),
            &gps.timestamp,
            s,
        );
    }

    if let Some(gps) = &frame.gps
        && elements.gps_tag
    {
        draw_gps_tag(img, gps.latitude, gps.longitude, s);
    }

    if elements.minimap {
        draw_minimap(img, all_frames, minimap_cache);
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// Tests
// ═══════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::vantrue_frames::{AccelerometerFrame, GpsFrame};

    fn synthetic(n: usize) -> Vec<TelemetryFrame> {
        (0..n)
            .map(|i| {
                let f = i as f64;
                TelemetryFrame {
                    doc_id: format!("Doc{}", i + 1),
                    gps: Some(GpsFrame {
                        timestamp: format!("2026:03:07 17:14:{:02}", i % 60),
                        epoch_s: 1_772_000_000.0 + f,
                        time_s: f,
                        latitude: 39.98 + f * 0.0004,
                        longitude: -3.92 + f * 0.0006,
                        speed: Some(40.0 + 30.0 * (f / n as f64).sin()),
                        heading: Some((f * 7.0).rem_euclid(360.0)),
                    }),
                    accel: Some(AccelerometerFrame {
                        x: ((f * 0.1) as f32).sin(),
                        y: ((f * 0.07) as f32).cos(),
                        z: -0.98,
                    }),
                }
            })
            .collect()
    }

    #[test]
    fn ui_scale_tracks_canvas_height() {
        assert!((ui_scale(2160) - 1.0).abs() < 1e-9);
        assert!((ui_scale(1080) - 0.5).abs() < 1e-9);
        assert!(ui_scale(4320) <= 2.0);
        assert!(ui_scale(360) >= 0.35);
    }

    #[test]
    fn renders_full_hud_at_4k_and_1080p_without_panic() {
        let frames = synthetic(60);
        let hist: Vec<(f32, f32)> = frames
            .iter()
            .rev()
            .take(40)
            .filter_map(|f| f.accel.as_ref().map(|a| (a.x, a.y)))
            .collect();
        for (w, h) in [(3840u32, 2160u32), (1920, 1080), (1280, 720)] {
            let cache = MinimapCache::build(&frames, scu(280, ui_scale(h)), scu(30, ui_scale(h)));
            let mut img = RgbaImage::new(w, h);
            draw_hud(
                &mut img,
                &frames[30],
                &frames[..31],
                120.0,
                &hist,
                &cache,
                HudElements::full(),
            );
            // Something must have been drawn
            assert!(img.pixels().any(|p| p.0[3] > 0), "empty HUD at {w}x{h}");
        }
    }

    #[test]
    fn arc_segments_never_smear_on_the_left_edge() {
        // An arc whose geometry extends past the left edge must not paint
        // column 0 (a negative f64 cast straight to u32 would saturate to 0).
        let mut img = RgbaImage::new(200, 200);
        draw_arc_segment(&mut img, 0, 100, 5, 40, PI, 2.0, NEON_CYAN);
        for y in 0..200 {
            let p = img.get_pixel(0, y);
            assert_eq!(p[3], 0, "pixel smeared at (0,{y})");
        }
    }
}

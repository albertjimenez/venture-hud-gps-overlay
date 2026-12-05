//! Render a synthetic HUD frame to a PNG for visual inspection — no dashcam
//! footage or exiftool needed.
//!
//! ```sh
//! cargo run --example preview -- hud.png 3840 2160
//! ```
//!
//! Arguments: `<out.png> [width] [height]` (defaults: 3840×2160).

use dashcam_hud_rs::hud::elements::HudElements;
use dashcam_hud_rs::hud::renderer::{MinimapCache, draw_hud, ui_scale};
use dashcam_hud_rs::telemetry::vantrue_frames::{AccelerometerFrame, GpsFrame, TelemetryFrame};
use image::RgbaImage;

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
                    // gentle S-curve route so the minimap has something to draw
                    latitude: 39.98 + (f * 0.0006).sin() * 0.004,
                    longitude: -3.92 + f * 0.0009,
                    speed: Some((60.0 + 45.0 * (f / 20.0).sin()).max(0.0)),
                    heading: Some((f * 9.0).rem_euclid(360.0)),
                }),
                accel: Some(AccelerometerFrame {
                    x: ((f * 0.35) as f32).sin() * 0.6,
                    y: ((f * 0.21) as f32).cos() * 0.4,
                    z: -0.98,
                }),
            }
        })
        .collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let out = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "hud_preview.png".into());
    let width: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(3840);
    let height: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2160);

    let frames = synthetic(120);
    let at = &frames[70];
    let history: Vec<(f32, f32)> = frames[..=70]
        .iter()
        .rev()
        .take(40)
        .filter_map(|f| f.accel.as_ref().map(|a| (a.x, a.y)))
        .collect();

    let s = ui_scale(height);
    let cache = MinimapCache::build(
        &frames,
        ((280.0 * s).round() as u32).max(40),
        ((30.0 * s).round() as u32).max(8),
    );

    let mut img = RgbaImage::new(width, height);
    draw_hud(
        &mut img,
        at,
        &frames[..=70],
        120.0,
        &history,
        &cache,
        HudElements::full(),
    );
    img.save(&out)?;
    println!("wrote {out} ({width}x{height})");
    Ok(())
}

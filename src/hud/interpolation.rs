use crate::telemetry::vantrue_frames::{AccelerometerFrame, GpsFrame, TelemetryFrame};

#[inline]
pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Interpolate an angle (degrees) along the *shortest* arc.
///
/// A naive lerp between 359° and 1° would sweep through 180° — the compass
/// would spin the wrong way. Taking the signed delta modulo 360 keeps the
/// interpolation on the short path and the result normalised to [0, 360).
#[inline]
pub fn lerp_angle(a: f64, b: f64, t: f64) -> f64 {
    let mut d = (b - a).rem_euclid(360.0);
    if d > 180.0 {
        d -= 360.0;
    }
    (a + d * t).rem_euclid(360.0)
}

fn interp_opt(a: Option<f64>, b: Option<f64>, t: f64) -> Option<f64> {
    match (a, b) {
        (Some(v1), Some(v2)) => Some(lerp(v1, v2, t)),
        (Some(v), None) | (None, Some(v)) => Some(v),
        _ => None,
    }
}

fn interp_accel(
    a: &Option<AccelerometerFrame>,
    b: &Option<AccelerometerFrame>,
    t: f64,
) -> Option<AccelerometerFrame> {
    match (a, b) {
        (Some(ax), Some(bx)) => Some(AccelerometerFrame {
            x: lerp(ax.x as f64, bx.x as f64, t) as f32,
            y: lerp(ax.y as f64, bx.y as f64, t) as f32,
            z: lerp(ax.z as f64, bx.z as f64, t) as f32,
        }),
        (Some(ax), None) | (None, Some(ax)) => Some(ax.clone()),
        _ => None,
    }
}

fn interp_gps(a: &Option<GpsFrame>, b: &Option<GpsFrame>, t: f64) -> Option<GpsFrame> {
    match (a, b) {
        (Some(ga), Some(gb)) => Some(GpsFrame {
            timestamp: ga.timestamp.clone(),
            latitude: lerp(ga.latitude, gb.latitude, t),
            longitude: lerp(ga.longitude, gb.longitude, t),
            speed: interp_opt(ga.speed, gb.speed, t),
            // Heading is an angle: interpolate along the shortest arc so a
            // turn across north (359° → 1°) doesn't sweep through 180°.
            heading: match (ga.heading, gb.heading) {
                (Some(h1), Some(h2)) => Some(lerp_angle(h1, h2, t)),
                (Some(h), None) | (None, Some(h)) => Some(h),
                _ => None,
            },
            epoch_s: interp_opt(Option::from(ga.epoch_s), Option::from(gb.epoch_s), t)?,
            time_s: interp_opt(Option::from(ga.time_s), Option::from(gb.time_s), t)?,
        }),
        (Some(g), None) | (None, Some(g)) => Some(g.clone()),
        _ => None,
    }
}

/// Interpolate between two telemetry frames at position t in [0, 1]
pub fn interpolate(a: &TelemetryFrame, b: &TelemetryFrame, t: f64) -> TelemetryFrame {
    TelemetryFrame {
        doc_id: a.doc_id.clone(),
        gps: interp_gps(&a.gps, &b.gps, t),
        accel: interp_accel(&a.accel, &b.accel, t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::vantrue_frames::{AccelerometerFrame, GpsFrame};

    fn frame(heading: Option<f64>) -> TelemetryFrame {
        TelemetryFrame {
            doc_id: "Doc1".into(),
            gps: Some(GpsFrame {
                timestamp: "2026:03:07 17:14:45Z".into(),
                epoch_s: 1_772_000_000.0,
                time_s: 0.0,
                latitude: 39.98,
                longitude: -3.92,
                speed: Some(72.0),
                heading,
            }),
            accel: Some(AccelerometerFrame {
                x: 0.0,
                y: 0.0,
                z: -0.98,
            }),
        }
    }

    #[test]
    fn lerp_angle_takes_the_short_path_across_north() {
        // 359° → 1° must pass through 0°, not through 180°
        let mid = lerp_angle(359.0, 1.0, 0.5);
        assert!(
            (mid - 0.0).abs() < 1e-9 || (mid - 360.0).abs() < 1e-9,
            "expected ~0°, got {mid}"
        );
    }

    #[test]
    fn lerp_angle_stays_in_range() {
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let v = lerp_angle(350.0, 20.0, t);
            assert!((0.0..360.0).contains(&v), "out of range: {v}");
        }
    }

    #[test]
    fn lerp_angle_endpoints_are_exact() {
        assert!((lerp_angle(10.0, 80.0, 0.0) - 10.0).abs() < 1e-9);
        assert!((lerp_angle(10.0, 80.0, 1.0) - 80.0).abs() < 1e-9);
    }

    #[test]
    fn lerp_angle_plain_direction_is_linear() {
        let v = lerp_angle(0.0, 90.0, 0.5);
        assert!((v - 45.0).abs() < 1e-9, "got {v}");
    }

    #[test]
    fn interpolate_uses_shortest_arc_for_heading() {
        let a = frame(Some(359.0));
        let b = frame(Some(1.0));
        let mid = interpolate(&a, &b, 0.5);
        let h = mid.gps.unwrap().heading.unwrap();
        assert!(h < 2.0 || h > 358.0, "heading swept the long way: {h}");
    }

    #[test]
    fn interpolate_missing_heading_stays_none() {
        let a = frame(None);
        let b = frame(None);
        let mid = interpolate(&a, &b, 0.5);
        assert!(mid.gps.unwrap().heading.is_none());
    }
}

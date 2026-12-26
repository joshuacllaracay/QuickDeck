//! The QuickDeck icon, drawn in code so no image file is needed. Also used by build.rs.

/// Two sliders on a rounded blue tile, as RGBA rows from the top.
pub fn render(size: u32) -> Vec<u8> {
    const SAMPLES: u32 = 4;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (mut tile, mut mark) = (0u32, 0u32);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let at = |p: u32, s: u32| {
                        (p as f32 + (s as f32 + 0.5) / SAMPLES as f32) / size as f32
                    };
                    let (u, v) = (at(x, sx), at(y, sy));
                    if pill(u, v, (0.03, 0.03, 0.97, 0.97), 0.22) {
                        tile += 1;
                        mark += u32::from(is_mark(u, v));
                    }
                }
            }
            let total = (SAMPLES * SAMPLES) as f32;
            let white = if tile == 0 {
                0.0
            } else {
                mark as f32 / tile as f32
            };
            for (blue_tile, full) in [(0.0, 255.0), (103.0, 255.0), (192.0, 255.0)] {
                out.push((blue_tile + (full - blue_tile) * white).round() as u8);
            }
            out.push((tile as f32 / total * 255.0).round() as u8);
        }
    }
    out
}

fn is_mark(u: f32, v: f32) -> bool {
    let track = |cy: f32| pill(u, v, (0.18, cy - 0.045, 0.82, cy + 0.045), 0.045);
    let knob = |cx: f32, cy: f32| (u - cx).hypot(v - cy) < 0.145;
    track(0.34) || track(0.66) || knob(0.64, 0.34) || knob(0.36, 0.66)
}

/// Inside a rounded rectangle given as (left, top, right, bottom)?
fn pill(u: f32, v: f32, r: (f32, f32, f32, f32), radius: f32) -> bool {
    let dx = (r.0 + radius - u).max(u - (r.2 - radius)).max(0.0);
    let dy = (r.1 + radius - v).max(v - (r.3 - radius)).max(0.0);
    u >= r.0 && u <= r.2 && v >= r.1 && v <= r.3 && dx.hypot(dy) <= radius
}

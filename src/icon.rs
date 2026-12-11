use ksni::Icon;

use crate::mihomo::Mode;

const SIZE: i32 = 64;
const SAMPLES: usize = 4;
const OFFLINE: [u8; 3] = [111, 122, 137];
const FEATURE: [u8; 3] = [255, 255, 255];
const TUN_FILL: [u8; 3] = [108, 250, 93];
const TUN_RING: [u8; 3] = [23, 37, 43];

pub fn icon(mode: Option<Mode>, tun: bool) -> Icon {
    let body_color = match mode {
        None => OFFLINE,
        Some(Mode::Rule) => [41, 105, 219],
        Some(Mode::Global) => [217, 102, 18],
        Some(Mode::Direct) => [16, 152, 132],
    };
    let show_tun = tun && mode.is_some();
    let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);

    for py in 0..SIZE {
        for px in 0..SIZE {
            let mut acc = [0.0f32; 4];
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = (px as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / SIZE as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / SIZE as f32;
                    let sample = sample_pixel(x, y, body_color, show_tun);
                    let a = sample[0] as f32 / 255.0;
                    acc[0] += a;
                    acc[1] += sample[1] as f32 * a;
                    acc[2] += sample[2] as f32 * a;
                    acc[3] += sample[3] as f32 * a;
                }
            }
            let n = (SAMPLES * SAMPLES) as f32;
            let alpha = acc[0] / n;
            let pixel = if alpha <= 0.001 {
                [0, 0, 0, 0]
            } else {
                [
                    (alpha * 255.0).round().clamp(0.0, 255.0) as u8,
                    (acc[1] / acc[0]).round().clamp(0.0, 255.0) as u8,
                    (acc[2] / acc[0]).round().clamp(0.0, 255.0) as u8,
                    (acc[3] / acc[0]).round().clamp(0.0, 255.0) as u8,
                ]
            };
            data.extend_from_slice(&pixel);
        }
    }

    Icon {
        width: SIZE,
        height: SIZE,
        data,
    }
}

fn sample_pixel(x: f32, y: f32, body_color: [u8; 3], show_tun: bool) -> [u8; 4] {
    if show_tun {
        let dx = x - 0.80;
        let dy = y - 0.80;
        let d2 = dx * dx + dy * dy;
        if d2 <= 0.125 * 0.125 {
            return [255, TUN_FILL[0], TUN_FILL[1], TUN_FILL[2]];
        }
        if d2 <= 0.172 * 0.172 {
            return [255, TUN_RING[0], TUN_RING[1], TUN_RING[2]];
        }
    }

    // Symmetrical Clash-style cat silhouette in normalized [0, 1] coordinates.
    let mx = (x - 0.5).abs();

    // Main cat head (slightly wider rounded cheek + tapered chin).
    let head_rx = if y > 0.56 {
        0.39 - (y - 0.56) * 0.22
    } else {
        0.39
    };
    let head_d = sd_ellipse(mx, y - 0.56, head_rx, 0.31);

    // Pointed cat ear (mirrored across x = 0.5) with softly rounded tip.
    let ear_d = sd_triangle(
        [mx, y],
        [0.09, 0.32],
        [0.36, 0.45],
        [0.32, 0.08],
    ) - 0.028;

    let silhouette = smin(head_d, ear_d, 0.045);
    if silhouette > 0.0 {
        return [0, 0, 0, 0];
    }

    // Expressive slightly upturned Clash cat eyes.
    let eye_x = mx - 0.15;
    let eye_y = y - 0.53;
    let (cos_a, sin_a) = (0.966, 0.259);
    let rx = eye_x * cos_a - eye_y * sin_a;
    let ry = eye_x * sin_a + eye_y * cos_a;
    let in_eye = sd_ellipse(rx, ry, 0.072, 0.046) <= 0.0;

    // Small inverted-triangle nose.
    let in_nose = sd_triangle([mx, y], [0.0, 0.69], [0.050, 0.632], [0.0, 0.632]) - 0.010 <= 0.0;

    // Clean whisker strokes tucked inside cheeks.
    let in_whisker =
        sd_segment([mx, y], [0.21, 0.625], [0.33, 0.605]) <= 0.015
            || sd_segment([mx, y], [0.20, 0.688], [0.31, 0.708]) <= 0.015;

    if in_eye || in_nose || in_whisker {
        [255, FEATURE[0], FEATURE[1], FEATURE[2]]
    } else {
        [255, body_color[0], body_color[1], body_color[2]]
    }
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

fn sd_ellipse(x: f32, y: f32, rx: f32, ry: f32) -> f32 {
    let nx = x / rx;
    let ny = y / ry;
    let len = (nx * nx + ny * ny).sqrt();
    if len == 0.0 {
        return -rx.min(ry);
    }
    let gx = nx / rx;
    let gy = ny / ry;
    (len - 1.0) / (gx * gx + gy * gy).sqrt() * len
}

fn sd_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let pa = [p[0] - a[0], p[1] - a[1]];
    let ba = [b[0] - a[0], b[1] - a[1]];
    let denom = ba[0] * ba[0] + ba[1] * ba[1];
    let h = ((pa[0] * ba[0] + pa[1] * ba[1]) / denom).clamp(0.0, 1.0);
    let dx = pa[0] - ba[0] * h;
    let dy = pa[1] - ba[1] * h;
    (dx * dx + dy * dy).sqrt()
}

fn sd_triangle(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    let d1 = sd_segment(p, a, b);
    let d2 = sd_segment(p, b, c);
    let d3 = sd_segment(p, c, a);
    let dist = d1.min(d2).min(d3);

    let s1 = cross(a, b, p);
    let s2 = cross(b, c, p);
    let s3 = cross(c, a, p);
    let inside = (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0);
    if inside { -dist } else { dist }
}

fn cross(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_distinct_argb_pixmaps_for_online_states() {
        let states = [
            (None, false),
            (Some(Mode::Rule), false),
            (Some(Mode::Global), false),
            (Some(Mode::Direct), false),
            (Some(Mode::Rule), true),
            (Some(Mode::Global), true),
            (Some(Mode::Direct), true),
        ];
        let mut rendered = Vec::new();
        for (mode, tun) in states {
            let icon = icon(mode, tun);
            assert_eq!((icon.width, icon.height), (SIZE, SIZE));
            assert_eq!(icon.data.len(), (SIZE * SIZE * 4) as usize);
            assert!(!rendered.contains(&icon.data));
            let dot = ((51 * SIZE + 51) * 4) as usize;
            if tun {
                assert_eq!(icon.data[dot..dot + 4], [255, TUN_FILL[0], TUN_FILL[1], TUN_FILL[2]]);
            }
            rendered.push(icon.data);
        }
        assert_eq!(icon(None, true).data, rendered[0]);
    }
}

use ksni::Icon;

use crate::mihomo::Mode;

const SIZE: i32 = 32;
const OFFLINE: [u8; 4] = [255, 111, 122, 137];

pub fn icon(mode: Option<Mode>, tun: bool) -> Icon {
    let color = match mode {
        None => OFFLINE,
        Some(Mode::Rule) => [255, 41, 105, 219],
        Some(Mode::Global) => [255, 201, 90, 16],
        Some(Mode::Direct) => [255, 11, 132, 117],
    };
    let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);

    for y in 0..SIZE {
        for x in 0..SIZE {
            let shield = match y {
                3..=19 => (3..=27).contains(&x),
                20..=28 => (y - 17..=47 - y).contains(&x),
                _ => false,
            };
            let mark = ((14..=16).contains(&x) && (8..=23).contains(&y))
                || ((8..=22).contains(&x) && (12..=14).contains(&y))
                || (((8..=10).contains(&x) || (20..=22).contains(&x)) && (9..=11).contains(&y));
            let dot_distance = (x - 24).pow(2) + (y - 24).pow(2);
            let pixel = if tun && mode.is_some() && dot_distance <= 36 {
                if dot_distance <= 16 {
                    [255, 108, 250, 93]
                } else {
                    [255, 23, 37, 43]
                }
            } else if shield && mark {
                [255, 255, 255, 255]
            } else if shield {
                color
            } else {
                [0, 0, 0, 0]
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
            assert_eq!((icon.width, icon.height), (32, 32));
            assert_eq!(icon.data.len(), 32 * 32 * 4);
            assert!(!rendered.contains(&icon.data));
            let dot = (24 * 32 + 24) * 4;
            if tun {
                assert_eq!(icon.data[dot..dot + 4], [255, 108, 250, 93]);
            }
            rendered.push(icon.data);
        }
        assert_eq!(icon(None, true).data, rendered[0]);
    }
}

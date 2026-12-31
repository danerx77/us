//! Proceduralnie rysowane ikony (RGBA) — aplikacja nie potrzebuje zewnętrznych plików graficznych,
//! a ikona zasobnika i okna wyglądają spójnie od pierwszego uruchomienia.
//!
//! Motyw graficzny: prostokąt „dysku” z diodą LED (wycięcie), w kolorze miętowym na ciemnym tle.
//! Docelowo docelowe zestawy `.ico` (wiele rozmiarów dla Windows) zastąpią tę generację — patrz plan-dzialania.md.

/// Ikona zasobnika 32×32: miętowy dysk z wyciętą diodą na przezroczystym tle.
pub fn tray_icon_rgba() -> (Vec<u8>, u32, u32) {
    draw_drive(32, [124, 227, 196, 255], None)
}

/// Ikona okna 128×128: ciemne, zaokrąglone tło + miętowy dysk.
pub fn window_icon_rgba() -> (Vec<u8>, u32, u32) {
    draw_drive(128, [124, 227, 196, 255], Some([23, 27, 34, 255]))
}

fn draw_drive(size: u32, fg: [u8; 4], bg: Option<[u8; 4]>) -> (Vec<u8>, u32, u32) {
    let s = size as f32;
    let mut pixels = vec![0u8; (size * size * 4) as usize];

    let in_rounded_rect = |x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32| -> bool {
        let qx = (x - cx).abs() - (hw - r);
        let qy = (y - cy).abs() - (hh - r);
        let ax = qx.max(0.0);
        let ay = qy.max(0.0);
        ax * ax + ay * ay <= r * r || (qx <= 0.0 && qy <= 0.0)
    };

    for py in 0..size {
        for px in 0..size {
            let x = px as f32 + 0.5;
            let y = py as f32 + 0.5;
            let mut color: [u8; 4] = [0, 0, 0, 0];

            if let Some(bg_color) = bg {
                if in_rounded_rect(x, y, s / 2.0, s / 2.0, s * 0.46, s * 0.46, s * 0.16) {
                    color = bg_color;
                }
            }

            // Korpus dysku.
            if in_rounded_rect(x, y, s / 2.0, s / 2.0, s * 0.34, s * 0.20, s * 0.07) {
                color = fg;
            }

            // Dioda LED: wycięcie (na oknie) albo przezroczysty otwór (zasobnik).
            let led_dx = x - s * 0.66;
            let led_dy = y - s / 2.0;
            let led_r = s * 0.045;
            if led_dx * led_dx + led_dy * led_dy <= led_r * led_r {
                color = match bg {
                    Some(bg_color) => [
                        bg_color[0].saturating_add(30),
                        bg_color[1].saturating_add(30),
                        bg_color[2].saturating_add(30),
                        255,
                    ],
                    None => [0, 0, 0, 0],
                };
            }

            let i = ((py * size + px) * 4) as usize;
            pixels[i..i + 4].copy_from_slice(&color);
        }
    }
    (pixels, size, size)
}

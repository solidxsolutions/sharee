// Draws the Sharee icon (gradient tile with "nearby" waves) and encodes PNG/ICO.
// Shared by build.rs (exe icon, window PNG) and the app (tray icon) via include!().
// No image crates needed.

#[allow(dead_code)]
pub fn render_icon(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    const SS: u32 = 4;
    let (c_top, c_bot) = ([0x3bu8, 0x82, 0xf6], [0x06u8, 0xb6, 0xd4]);
    for py in 0..size {
        for px in 0..size {
            let mut bg = 0u32;
            let mut fg = 0u32;
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) / s;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) / s;
                    if in_rounded_rect(x, y, 0.03, 0.03, 0.97, 0.97, 0.23) {
                        bg += 1;
                        if in_glyph(x, y) {
                            fg += 1;
                        }
                    }
                }
            }
            let n = (SS * SS) as f32;
            let a_bg = bg as f32 / n;
            let a_fg = fg as f32 / n;
            let t = ((px as f32 / s) * 0.55 + (py as f32 / s) * 0.45).clamp(0.0, 1.0);
            let base: Vec<f32> = (0..3)
                .map(|i| c_top[i] as f32 * (1.0 - t) + c_bot[i] as f32 * t)
                .collect();
            let i = ((py * size + px) * 4) as usize;
            if a_bg > 0.0 {
                // white glyph over gradient (glyph coverage is relative to tile coverage)
                let k = if a_bg > 0.0 { a_fg / a_bg } else { 0.0 };
                for c in 0..3 {
                    out[i + c] = (base[c] * (1.0 - k) + 255.0 * k).round() as u8;
                }
                out[i + 3] = (a_bg * 255.0).round() as u8;
            }
        }
    }
    out
}

fn in_rounded_rect(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let cx = x.clamp(x0 + r, x1 - r);
    let cy = y.clamp(y0 + r, y1 - r);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= r * r
}

fn in_glyph(x: f32, y: f32) -> bool {
    let (cx, cy) = (0.5f32, 0.66f32);
    let (dx, dy) = (x - cx, y - cy);
    let d = (dx * dx + dy * dy).sqrt();
    if d <= 0.075 {
        return true;
    }
    let half_w = 0.034f32;
    let span = 48f32.to_radians();
    for r in [0.2f32, 0.33] {
        let ang = dx.atan2(-dy); // 0 = straight up
        if ang.abs() <= span {
            if (d - r).abs() <= half_w {
                return true;
            }
        } else {
            for sgn in [-1.0f32, 1.0] {
                let ex = cx + r * (sgn * span).sin();
                let ey = cy - r * span.cos();
                let (ddx, ddy) = (x - ex, y - ey);
                if ddx * ddx + ddy * ddy <= half_w * half_w {
                    return true;
                }
            }
        }
    }
    false
}

#[allow(dead_code)]
fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (n, t) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *t = c;
    }
    let mut c = 0xFFFF_FFFFu32;
    for b in data {
        c = table[((c ^ *b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

#[allow(dead_code)]
pub fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(((w * 4 + 1) * h) as usize);
    for y in 0..h as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * w as usize * 4..(y + 1) * w as usize * 4]);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, c) in blocks.iter().enumerate() {
        z.push(if i + 1 == blocks.len() { 1 } else { 0 });
        let len = c.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for x in &raw {
        a = (a + *x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |ty: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut td = ty.to_vec();
        td.extend_from_slice(data);
        out.extend_from_slice(&td);
        out.extend_from_slice(&crc32(&td).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

/// .ico containing PNG images of the given sizes.
#[allow(dead_code)]
pub fn encode_ico(sizes: &[u32]) -> Vec<u8> {
    let pngs: Vec<(u32, Vec<u8>)> = sizes.iter().map(|&s| (s, encode_png(s, s, &render_icon(s)))).collect();
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(pngs.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pngs.len() as u32;
    for (s, data) in &pngs {
        let d = if *s >= 256 { 0u8 } else { *s as u8 };
        out.extend_from_slice(&[d, d, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &pngs {
        out.extend_from_slice(data);
    }
    out
}

// Sharee's two transfer arrows form one continuous S. Coordinates are in a
// 100-unit square, shared with the Android adaptive and notification vectors.
// Included by the daemon build script, tray and scripts/render-icons.rs.

fn arrow_distance(x: f32, y: f32) -> f32 {
    let bend = ((x.min(39.) - 39.).hypot(y - 38.) - 12.).abs();
    let shaft = (x - x.clamp(39., 74.)).hypot(y - 26.);
    let middle = (x - x.clamp(39., 61.)).hypot(y - 50.);
    let t = ((74. - x + (y - 26.).abs()) / 2.).clamp(0., 10.);
    let tip = (x - 74. + t).hypot((y - 26.).abs() - t);
    // Restrict the semicircle to the left of its centre.
    let arc = if x <= 39. { bend } else { f32::INFINITY };
    arc.min(shaft).min(middle).min(tip) - 5.
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0., 1.))
}

fn glass(x: f32, y: f32, edge: f32, glyph: f32) -> [f32; 3] {
    let blue = mix([53., 178., 255.], [20., 64., 223.], (x + 1.6 * y) / 195.);
    let glow = |cx: f32, cy: f32, radius: f32| {
        (1. - ((x - cx).powi(2) + (y - cy).powi(2)) / radius.powi(2)).max(0.).powi(2)
    };
    let base = mix(blue, [60., 245., 245.], glow(7., 86., 78.));
    let base = mix(base, [110., 62., 252.], glow(95., 92., 65.));
    let sheen = (58. - 0.004 * (x - 10.).powi(2) - y).clamp(0., 1.);
    let base = mix(base, [235., 255., 255.], sheen * (0.24 - y * 0.003));
    let base = mix(base, [7., 29., 142.], 0.25 * (1. - glyph / 5.).max(0.));
    mix(base, [255.; 3], (1. - edge / 2.).max(0.) * (0.8 - y * 0.005))
}

#[allow(dead_code)]
pub fn render_icon(size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    const SS: u32 = 4;
    let scale = 100. / (size * SS) as f32;
    for (idx, pixel) in out.chunks_exact_mut(4).enumerate() {
        let mut sum = [0.; 3];
        let mut n = 0;
        for sy in 0..SS {
            for sx in 0..SS {
                let x = ((idx as u32 % size * SS + sx) as f32 + 0.5) * scale;
                let y = ((idx as u32 / size * SS + sy) as f32 + 0.5) * scale;
                let edge = 25. - ((x - 50.).abs() - 23.).max(0.)
                    .hypot(((y - 50.).abs() - 23.).max(0.));
                if edge < 0. { continue; }
                let d = arrow_distance(x, y).min(arrow_distance(100. - x, 100. - y));
                let color = if d <= 0. {
                    mix([255.; 3], [170., 251., 255.], (y - 45.) / 40.)
                } else {
                    glass(x, y, edge, d)
                };
                for i in 0..3 { sum[i] += color[i]; }
                n += 1;
            }
        }
        if n > 0 {
            for i in 0..3 { pixel[i] = (sum[i] / n as f32).round() as u8; }
            pixel[3] = (255. * n as f32 / (SS * SS) as f32).round() as u8;
        }
    }
    out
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

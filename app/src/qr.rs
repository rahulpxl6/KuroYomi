//! Pure-Rust QR Code generator (Byte mode, Error Correction Level L, Versions 1..=10)
//! for SyncYomi pairing without pulling in external QR crates.

/// `(data_codewords, ec_codewords_per_block, num_blocks)` for ECC Level L, Versions 1..=10.
const VER_L: [(usize, usize, usize); 10] = [
    (19, 7, 1),   // V1  21x21
    (34, 10, 1),  // V2  25x25
    (55, 15, 1),  // V3  29x29
    (80, 20, 1),  // V4  33x33
    (108, 26, 1), // V5  37x37
    (136, 18, 2), // V6  41x41
    (156, 20, 2), // V7  45x45
    (194, 24, 2), // V8  49x49
    (232, 30, 2), // V9  53x53
    (274, 18, 4), // V10 57x57
];

const ALIGN: [&[usize]; 10] = [
    &[],
    &[6, 18],
    &[6, 22],
    &[6, 26],
    &[6, 30],
    &[6, 34],
    &[6, 22, 38],
    &[6, 24, 42],
    &[6, 26, 46],
    &[6, 28, 50],
];

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            r ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    r
}

fn rs_generator(degree: usize) -> Vec<u8> {
    let mut g = vec![1u8];
    let mut root = 1u8;
    for _ in 0..degree {
        let mut next = vec![0u8; g.len() + 1];
        for (i, &c) in g.iter().enumerate() {
            next[i] ^= c;
            next[i + 1] ^= gf_mul(c, root);
        }
        g = next;
        root = gf_mul(root, 2);
    }
    g
}

fn rs_remainder(data: &[u8], degree: usize) -> Vec<u8> {
    let gpoly = rs_generator(degree);
    let mut rem = vec![0u8; degree];
    for &b in data {
        let factor = b ^ rem[0];
        rem.remove(0);
        rem.push(0);
        if factor != 0 {
            for (r, &g) in rem.iter_mut().zip(gpoly[1..].iter()) {
                *r ^= gf_mul(g, factor);
            }
        }
    }
    rem
}

fn encode_data(payload: &[u8]) -> Result<(usize, Vec<u8>), String> {
    let ver = VER_L
        .iter()
        .enumerate()
        .find_map(|(i, &(cap, _, _))| {
            let v = i + 1;
            let len_bits = if v <= 9 { 8 } else { 16 };
            let total_bits = 4 + len_bits + payload.len() * 8;
            (total_bits <= cap * 8).then_some(v)
        })
        .ok_or_else(|| "Pairing payload is too long for QR code".to_string())?;
    let (data_cap, ec_len, blocks) = VER_L[ver - 1];
    let mut bits = Vec::with_capacity(data_cap * 8);
    let push_bits = |out: &mut Vec<bool>, val: u32, n: usize| {
        for i in (0..n).rev() {
            out.push(((val >> i) & 1) != 0);
        }
    };
    push_bits(&mut bits, 0b0100, 4); // Byte mode
    push_bits(&mut bits, payload.len() as u32, if ver <= 9 { 8 } else { 16 });
    for &b in payload {
        push_bits(&mut bits, b as u32, 8);
    }
    let rem_cap = data_cap * 8 - bits.len();
    push_bits(&mut bits, 0, rem_cap.min(4));
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let mut codewords = Vec::with_capacity(data_cap);
    for chunk in bits.chunks(8) {
        let mut b = 0u8;
        for &bit in chunk {
            b = (b << 1) | u8::from(bit);
        }
        codewords.push(b);
    }
    for pad in [0xECu8, 0x11u8].into_iter().cycle() {
        if codewords.len() >= data_cap {
            break;
        }
        codewords.push(pad);
    }
    let base_len = data_cap / blocks;
    let extra = data_cap % blocks;
    let mut data_blocks = Vec::with_capacity(blocks);
    let mut ec_blocks = Vec::with_capacity(blocks);
    let mut off = 0;
    for b in 0..blocks {
        let len = base_len + usize::from(b >= blocks - extra);
        let slice = &codewords[off..off + len];
        off += len;
        data_blocks.push(slice.to_vec());
        ec_blocks.push(rs_remainder(slice, ec_len));
    }
    let mut out = Vec::new();
    let max_d = data_blocks.iter().map(Vec::len).max().unwrap_or(0);
    for i in 0..max_d {
        for blk in &data_blocks {
            if let Some(&byte) = blk.get(i) {
                out.push(byte);
            }
        }
    }
    for i in 0..ec_len {
        for blk in &ec_blocks {
            if let Some(&byte) = blk.get(i) {
                out.push(byte);
            }
        }
    }
    Ok((ver, out))
}

#[derive(Clone)]
pub struct QrMatrix {
    pub size: usize,
    pub modules: Vec<bool>,
}

impl QrMatrix {
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }
}

fn format_bits(mask: u8) -> u16 {
    // ECC Level L = 0b01
    let data = (0b01u16 << 3) | (mask as u16);
    let mut rem = data << 10;
    for i in (10..=14).rev() {
        if ((rem >> i) & 1) != 0 {
            rem ^= 0x537 << (i - 10);
        }
    }
    ((data << 10) | rem) ^ 0x5412
}

fn version_bits(ver: usize) -> u32 {
    let mut rem = (ver as u32) << 12;
    for i in (12..=17).rev() {
        if ((rem >> i) & 1) != 0 {
            rem ^= 0x1F25 << (i - 12);
        }
    }
    ((ver as u32) << 12) | rem
}

fn place_finder(grid: &mut [bool], func: &mut [bool], n: usize, ox: usize, oy: usize) {
    for dy in -1i32..=7 {
        for dx in -1i32..=7 {
            let (x, y) = (ox as i32 + dx, oy as i32 + dy);
            if x < 0 || y < 0 || x >= n as i32 || y >= n as i32 {
                continue;
            }
            let dark = (0..=6).contains(&dx)
                && (0..=6).contains(&dy)
                && (dx == 0 || dx == 6 || dy == 0 || dy == 6 || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
            let idx = y as usize * n + x as usize;
            grid[idx] = dark;
            func[idx] = true;
        }
    }
}

fn place_align(grid: &mut [bool], func: &mut [bool], n: usize, cx: usize, cy: usize) {
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            let (x, y) = ((cx as i32 + dx) as usize, (cy as i32 + dy) as usize);
            let idx = y * n + x;
            grid[idx] = dx.abs().max(dy.abs()) != 1;
            func[idx] = true;
        }
    }
}

/// Encodes UTF-8 text into an ECC-L QR matrix.
pub fn encode(text: &str) -> Result<QrMatrix, String> {
    let (ver, stream) = encode_data(text.as_bytes())?;
    let n = 17 + 4 * ver;
    let mut base = vec![false; n * n];
    let mut func = vec![false; n * n];
    place_finder(&mut base, &mut func, n, 0, 0);
    place_finder(&mut base, &mut func, n, n - 7, 0);
    place_finder(&mut base, &mut func, n, 0, n - 7);
    for i in 8..n - 8 {
        let dark = i % 2 == 0;
        base[6 * n + i] = dark;
        func[6 * n + i] = true;
        base[i * n + 6] = dark;
        func[i * n + 6] = true;
    }
    let pos = ALIGN[ver - 1];
    for &y in pos {
        for &x in pos {
            if (x == 6 && y == 6) || (x == 6 && y == n - 7) || (x == n - 7 && y == 6) {
                continue;
            }
            place_align(&mut base, &mut func, n, x, y);
        }
    }
    // Dark module + reserve format info areas
    base[(4 * ver + 9) * n + 8] = true;
    func[(4 * ver + 9) * n + 8] = true;
    for i in 0..9 {
        func[8 * n + i] = true;
        func[i * n + 8] = true;
    }
    for i in 0..8 {
        func[8 * n + (n - 1 - i)] = true;
        func[(n - 1 - i) * n + 8] = true;
    }
    if ver >= 7 {
        let vbits = version_bits(ver);
        for i in 0..18 {
            let dark = ((vbits >> i) & 1) != 0;
            let a = n - 11 + (i % 3);
            let b = i / 3;
            base[b * n + a] = dark;
            func[b * n + a] = true;
            base[a * n + b] = dark;
            func[a * n + b] = true;
        }
    }

    // Place data bits in zig-zag columns
    let mut bit_idx = 0usize;
    let total_bits = stream.len() * 8;
    let mut x = n as i32 - 1;
    let mut up = true;
    while x > 0 {
        if x == 6 {
            x -= 1;
        }
        for step in 0..n {
            let y = if up { n - 1 - step } else { step };
            for dx in [0i32, -1] {
                let cx = (x + dx) as usize;
                let idx = y * n + cx;
                if !func[idx] {
                    if bit_idx < total_bits {
                        base[idx] = ((stream[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) != 0;
                        bit_idx += 1;
                    }
                }
            }
        }
        up = !up;
        x -= 2;
    }

    // Pick lowest-penalty mask among 0..8
    let mut best = None;
    let mut best_score = u32::MAX;
    for mask in 0..8u8 {
        let mut grid = base.clone();
        for y in 0..n {
            for x in 0..n {
                let idx = y * n + x;
                if func[idx] {
                    continue;
                }
                let flip = match mask {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => ((y / 2) + (x / 3)) % 2 == 0,
                    5 => ((x * y) % 2) + ((x * y) % 3) == 0,
                    6 => (((x * y) % 2) + ((x * y) % 3)) % 2 == 0,
                    _ => (((x + y) % 2) + ((x * y) % 3)) % 2 == 0,
                };
                if flip {
                    grid[idx] = !grid[idx];
                }
            }
        }
        let fb = format_bits(mask);
        for i in 0..6 {
            grid[8 * n + i] = ((fb >> i) & 1) != 0;
            grid[(n - 1 - i) * n + 8] = ((fb >> i) & 1) != 0;
        }
        grid[8 * n + 7] = ((fb >> 6) & 1) != 0;
        grid[(n - 7) * n + 8] = ((fb >> 6) & 1) != 0;
        grid[8 * n + 8] = ((fb >> 7) & 1) != 0;
        grid[8 * n + (n - 8)] = ((fb >> 7) & 1) != 0;
        grid[7 * n + 8] = ((fb >> 8) & 1) != 0;
        grid[8 * n + (n - 7)] = ((fb >> 8) & 1) != 0;
        for i in 9..15 {
            let dark = ((fb >> i) & 1) != 0;
            grid[(14 - i) * n + 8] = dark;
            grid[8 * n + (n - 15 + i)] = dark;
        }
        let score = penalty(&grid, n);
        if score < best_score {
            best_score = score;
            best = Some(grid);
        }
    }
    Ok(QrMatrix { size: n, modules: best.unwrap() })
}

fn penalty(grid: &[bool], n: usize) -> u32 {
    let mut p = 0u32;
    for y in 0..n {
        let mut run = 1u32;
        for x in 1..n {
            if grid[y * n + x] == grid[y * n + x - 1] {
                run += 1;
            } else {
                if run >= 5 {
                    p += 3 + (run - 5);
                }
                run = 1;
            }
        }
        if run >= 5 {
            p += 3 + (run - 5);
        }
    }
    for x in 0..n {
        let mut run = 1u32;
        for y in 1..n {
            if grid[y * n + x] == grid[(y - 1) * n + x] {
                run += 1;
            } else {
                if run >= 5 {
                    p += 3 + (run - 5);
                }
                run = 1;
            }
        }
        if run >= 5 {
            p += 3 + (run - 5);
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_syncyomi_pairing_payload_with_valid_finders() {
        let payload = r#"{"host":"https://sync.example.com","key":"abc123"}"#;
        let qr = encode(payload).unwrap();
        assert!(qr.size >= 29 && qr.size <= 57);
        // Check top-left, top-right, bottom-left finder corners are dark.
        assert!(qr.get(0, 0));
        assert!(qr.get(6, 0));
        assert!(qr.get(3, 3));
        assert!(qr.get(qr.size - 1, 0));
        assert!(qr.get(0, qr.size - 1));
    }
}

//! Pure-Rust QR Code generator (Byte mode, Error Correction Level L, Versions 1..=10)
//! and SyncYomi pairing URI/JSON helpers without pulling in external QR crates.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingConfig {
    pub host: String,
    pub key: String,
    pub device_id: String,
}

fn validate_pairing(host: &str, key: &str, device_id: &str) -> Result<PairingConfig, String> {
    let h = host.trim().trim_end_matches('/');
    let k = key.trim();
    let d = device_id.trim();
    if h.is_empty() {
        return Err("Enter a SyncYomi server URL first.".into());
    }
    let lower = h.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("SyncYomi server URL must start with http:// or https://".into());
    }
    let uri: ureq::http::Uri = h
        .parse()
        .map_err(|_| "SyncYomi server URL is invalid.".to_string())?;
    let auth_host = uri
        .authority()
        .map(|a| a.host())
        .unwrap_or("");
    if auth_host.is_empty() {
        return Err("SyncYomi server URL is missing a host.".into());
    }
    if k.is_empty() {
        return Err("Enter a SyncYomi API key first.".into());
    }
    Ok(PairingConfig {
        host: h.to_owned(),
        key: k.to_owned(),
        device_id: d.to_owned(),
    })
}

fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn pct_decode(s: &str) -> Result<String, String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("Invalid percent-encoding in pairing URI.".into());
            }
            let hi = hex_digit(bytes[i + 1]).ok_or("Invalid percent-encoding in pairing URI.")?;
            let lo = hex_digit(bytes[i + 2]).ok_or("Invalid percent-encoding in pairing URI.")?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "Pairing URI contains invalid UTF-8.".to_string())
}

/// Formats a compact standard `syncyomi://pair?...` deep-link URI suitable for QR encoding.
pub fn format_pairing_uri(cfg: &PairingConfig) -> Result<String, String> {
    let c = validate_pairing(&cfg.host, &cfg.key, &cfg.device_id)?;
    let mut uri = format!("syncyomi://pair?host={}&key={}", pct_encode(&c.host), pct_encode(&c.key));
    if !c.device_id.is_empty() {
        uri.push_str("&device_id=");
        uri.push_str(&pct_encode(&c.device_id));
    }
    Ok(uri)
}

/// Formats a portable JSON pairing payload including the `syncyomi://pair?...` URI.
pub fn format_pairing_json(cfg: &PairingConfig) -> Result<String, String> {
    let c = validate_pairing(&cfg.host, &cfg.key, &cfg.device_id)?;
    let uri = format_pairing_uri(&c)?;
    Ok(serde_json::json!({
        "host": c.host,
        "key": c.key,
        "device_id": c.device_id,
        "uri": uri,
    })
    .to_string())
}

/// Parses either a `syncyomi://pair?...` deep-link URI or a JSON pairing object.
pub fn parse_pairing(raw: &str) -> Result<PairingConfig, String> {
    parse_pairing_depth(raw, 0)
}

fn parse_pairing_depth(raw: &str, depth: u8) -> Result<PairingConfig, String> {
    if depth > 2 {
        return Err("Pairing payload nested too deeply.".into());
    }
    let s = raw.trim();
    if s.is_empty() {
        return Err("Paste a pairing JSON or syncyomi:// URI first.".into());
    }
    if s.len() >= 11 && s[..11].eq_ignore_ascii_case("syncyomi://") {
        let rest = &s[11..];
        let (path, query) = rest.split_once('?').ok_or("Pairing URI is missing query parameters.")?;
        let path_clean = path.trim_matches('/');
        if !path_clean.is_empty() && !path_clean.eq_ignore_ascii_case("pair") {
            return Err("Unsupported SyncYomi pairing URI path.".into());
        }
        let mut host = String::new();
        let mut key = String::new();
        let mut device_id = String::new();
        let q_no_frag = query.split('#').next().unwrap_or(query);
        for part in q_no_frag.split('&') {
            if part.is_empty() {
                continue;
            }
            let (k, v) = part.split_once('=').ok_or("Malformed parameter in pairing URI.")?;
            let decoded = pct_decode(v)?;
            match k.to_ascii_lowercase().as_str() {
                "host" | "url" | "server" => host = decoded,
                "key" | "api_key" | "apikey" => key = decoded,
                "device_id" | "deviceid" => device_id = decoded,
                _ => {}
            }
        }
        return validate_pairing(&host, &key, &device_id);
    }
    let val: serde_json::Value =
        serde_json::from_str(s).map_err(|_| "Invalid pairing payload (expected JSON or syncyomi://pair?... URI).")?;
    if !val.is_object() {
        return Err("Pairing JSON must be an object.".into());
    }
    let pick = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| val[*n].as_str())
            .unwrap_or("")
            .to_owned()
    };
    let host = pick(&["host", "url", "server"]);
    let key = pick(&["key", "api_key", "apiKey"]);
    let device_id = pick(&["device_id", "deviceId"]);
    if host.is_empty() && key.is_empty() && let Some(uri) = val["uri"].as_str() {
        return parse_pairing_depth(uri, depth + 1);
    }
    validate_pairing(&host, &key, &device_id)
}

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

    /// Renders this matrix into a tightly packed RGBA8/BGRA8 buffer with integer module scaling
    /// and a white quiet zone so GPUI draws crisp edges with zero subpixel seams (`Lab v2` Tab 20 `Var C`).
    pub fn to_rgba(&self, quiet: usize, scale: usize) -> (u32, u32, Vec<u8>) {
        let s = scale.max(1);
        let side_modules = self.size + quiet * 2;
        let side_px = side_modules * s;
        let mut buf = vec![255u8; side_px * side_px * 4];
        for y in 0..self.size {
            for x in 0..self.size {
                if !self.get(x, y) {
                    continue;
                }
                let py0 = (y + quiet) * s;
                let px0 = (x + quiet) * s;
                for dy in 0..s {
                    let row = (py0 + dy) * side_px;
                    for dx in 0..s {
                        let off = (row + px0 + dx) * 4;
                        buf[off] = 0;
                        buf[off + 1] = 0;
                        buf[off + 2] = 0;
                        buf[off + 3] = 255;
                    }
                }
            }
        }
        (side_px as u32, side_px as u32, buf)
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
                if !func[idx] && bit_idx < total_bits {
                    base[idx] = ((stream[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) != 0;
                    bit_idx += 1;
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
        // ISO/IEC 18004 Figure 25: MSB (bit 14) starts at (0, 8) and (8, n-1); LSB (bit 0) ends at (8, 0) and (n-1, 8).
        for i in 0..6 {
            let dark = ((fb >> (14 - i)) & 1) != 0;
            grid[8 * n + i] = dark;
            grid[(n - 1 - i) * n + 8] = dark;
        }
        grid[8 * n + 7] = ((fb >> 8) & 1) != 0;
        grid[(n - 7) * n + 8] = ((fb >> 8) & 1) != 0;
        grid[8 * n + 8] = ((fb >> 7) & 1) != 0;
        grid[8 * n + (n - 8)] = ((fb >> 7) & 1) != 0;
        grid[7 * n + 8] = ((fb >> 6) & 1) != 0;
        grid[8 * n + (n - 7)] = ((fb >> 6) & 1) != 0;
        for i in 0..6 {
            let dark = ((fb >> i) & 1) != 0;
            grid[i * n + 8] = dark;
            grid[8 * n + (n - 1 - i)] = dark;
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
    const FINDER_A: [bool; 11] = [true, false, true, true, true, false, true, false, false, false, false];
    const FINDER_B: [bool; 11] = [false, false, false, false, true, false, true, true, true, false, true];
    let mut p = 0u32;
    // Rule N1: adjacent same-color runs >= 5 in rows and columns.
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
    // Rule N2: 2x2 blocks of the same color.
    for y in 0..n.saturating_sub(1) {
        for x in 0..n.saturating_sub(1) {
            let c = grid[y * n + x];
            if grid[y * n + x + 1] == c && grid[(y + 1) * n + x] == c && grid[(y + 1) * n + x + 1] == c {
                p += 3;
            }
        }
    }
    // Rule N3: finder-like 1:1:3:1:1 patterns preceded or followed by 4 light modules.
    if n >= 11 {
        for y in 0..n {
            for x in 0..=n - 11 {
                let slice = &grid[y * n + x..y * n + x + 11];
                if slice == FINDER_A || slice == FINDER_B {
                    p += 40;
                }
            }
        }
        for x in 0..n {
            for y in 0..=n - 11 {
                let matches_a = (0..11).all(|k| grid[(y + k) * n + x] == FINDER_A[k]);
                let matches_b = (0..11).all(|k| grid[(y + k) * n + x] == FINDER_B[k]);
                if matches_a || matches_b {
                    p += 40;
                }
            }
        }
    }
    // Rule N4: balance of dark modules relative to 50%.
    let dark = grid.iter().filter(|&&m| m).count() as i64;
    let total = (n * n) as i64;
    let pct = (dark * 100) / total;
    let prev5 = (pct / 5) * 5;
    let next5 = prev5 + 5;
    let steps = ((prev5 - 50).abs() / 5).min((next5 - 50).abs() / 5);
    p += (steps * 10) as u32;
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gf_pow(mut base: u8, mut exp: usize) -> u8 {
        let mut r = 1u8;
        while exp > 0 {
            if exp & 1 != 0 {
                r = gf_mul(r, base);
            }
            base = gf_mul(base, base);
            exp >>= 1;
        }
        r
    }

    fn poly_eval(coeffs: &[u8], x: u8) -> u8 {
        let mut acc = 0u8;
        for &c in coeffs {
            acc = gf_mul(acc, x) ^ c;
        }
        acc
    }

    fn bch_rem(val: u32, degree: usize, poly: u32) -> u32 {
        let mut rem = val;
        for i in (degree..=(degree + 14)).rev() {
            if ((rem >> i) & 1) != 0 {
                rem ^= poly << (i - degree);
            }
        }
        rem
    }

    fn decode_byte_mode(qr: &QrMatrix) -> String {
        let n = qr.size;
        assert!((n - 17).is_multiple_of(4));
        let ver = (n - 17) / 4;
        // Read BOTH ISO/IEC 18004 format-info copies (MSB bit 14 first).
        let mut fmt1 = 0u16;
        for i in 0..6 {
            fmt1 = (fmt1 << 1) | u16::from(qr.get(i, 8));
        }
        fmt1 = (fmt1 << 1) | u16::from(qr.get(7, 8));
        fmt1 = (fmt1 << 1) | u16::from(qr.get(8, 8));
        fmt1 = (fmt1 << 1) | u16::from(qr.get(8, 7));
        for i in (0..6).rev() {
            fmt1 = (fmt1 << 1) | u16::from(qr.get(8, i));
        }
        let mut fmt2 = 0u16;
        for i in 0..7 {
            fmt2 = (fmt2 << 1) | u16::from(qr.get(8, n - 1 - i));
        }
        for i in 0..8 {
            fmt2 = (fmt2 << 1) | u16::from(qr.get(n - 8 + i, 8));
        }
        assert_eq!(fmt1, fmt2, "format info copies must match");
        let raw_fmt = fmt1 ^ 0x5412;
        assert_eq!(bch_rem(raw_fmt as u32, 10, 0x537), 0, "format BCH check failed");
        assert_eq!((raw_fmt >> 13) & 0b11, 0b01, "expected ECC level L");
        let mask = ((raw_fmt >> 10) & 0b111) as u8;
        assert!(qr.get(8, 4 * ver + 9), "dark module missing");

        // Verify both version-info copies on V7+.
        if ver >= 7 {
            let mut v1 = 0u32;
            let mut v2 = 0u32;
            for i in 0..18 {
                let a = n - 11 + (i % 3);
                let b = i / 3;
                v1 |= u32::from(qr.get(a, b)) << i;
                v2 |= u32::from(qr.get(b, a)) << i;
            }
            assert_eq!(v1, v2, "version info copies must match");
            assert_eq!(bch_rem(v1, 12, 0x1F25), 0, "version BCH check failed");
            assert_eq!((v1 >> 12) as usize, ver);
        }

        // Rebuild function-module map to extract raw codewords in zig-zag order.
        let mut func = vec![false; n * n];
        let mut dummy = vec![false; n * n];
        place_finder(&mut dummy, &mut func, n, 0, 0);
        place_finder(&mut dummy, &mut func, n, n - 7, 0);
        place_finder(&mut dummy, &mut func, n, 0, n - 7);
        for i in 8..n - 8 {
            func[6 * n + i] = true;
            func[i * n + 6] = true;
        }
        let pos = ALIGN[ver - 1];
        for &y in pos {
            for &x in pos {
                if (x == 6 && y == 6) || (x == 6 && y == n - 7) || (x == n - 7 && y == 6) {
                    continue;
                }
                place_align(&mut dummy, &mut func, n, x, y);
            }
        }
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
            for i in 0..18 {
                let a = n - 11 + (i % 3);
                let b = i / 3;
                func[b * n + a] = true;
                func[a * n + b] = true;
            }
        }

        let (data_cap, ec_len, blocks) = VER_L[ver - 1];
        let total_cw = data_cap + ec_len * blocks;
        let mut stream = Vec::with_capacity(total_cw * 8);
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
                    if !func[y * n + cx] {
                        let flip = match mask {
                            0 => (cx + y).is_multiple_of(2),
                            1 => y.is_multiple_of(2),
                            2 => cx.is_multiple_of(3),
                            3 => (cx + y).is_multiple_of(3),
                            4 => ((y / 2) + (cx / 3)).is_multiple_of(2),
                            5 => ((cx * y) % 2) + ((cx * y) % 3) == 0,
                            6 => (((cx * y) % 2) + ((cx * y) % 3)).is_multiple_of(2),
                            _ => (((cx + y) % 2) + ((cx * y) % 3)).is_multiple_of(2),
                        };
                        stream.push(qr.get(cx, y) ^ flip);
                    }
                }
            }
            up = !up;
            x -= 2;
        }
        let codewords: Vec<u8> = stream
            .as_chunks::<8>()
            .0
            .iter()
            .take(total_cw)
            .map(|c| c.iter().fold(0u8, |acc, &b| (acc << 1) | u8::from(b)))
            .collect();

        // De-interleave data + EC blocks and check all RS syndromes are zero.
        let base_len = data_cap / blocks;
        let extra = data_cap % blocks;
        let mut data_blocks: Vec<Vec<u8>> = (0..blocks).map(|_| Vec::new()).collect();
        let mut idx = 0;
        for i in 0..base_len + usize::from(extra > 0) {
            for (b, block) in data_blocks.iter_mut().enumerate() {
                let want = base_len + usize::from(b >= blocks - extra);
                if i < want {
                    block.push(codewords[idx]);
                    idx += 1;
                }
            }
        }
        let mut ec_blocks: Vec<Vec<u8>> = (0..blocks).map(|_| Vec::new()).collect();
        for _ in 0..ec_len {
            for block in &mut ec_blocks {
                block.push(codewords[idx]);
                idx += 1;
            }
        }
        for b in 0..blocks {
            let mut full = data_blocks[b].clone();
            full.extend_from_slice(&ec_blocks[b]);
            for root in 0..ec_len {
                assert_eq!(poly_eval(&full, gf_pow(2, root)), 0, "RS syndrome failed on block {b}, root {root}");
            }
        }
        let flat: Vec<u8> = data_blocks.into_iter().flatten().collect();
        let mut bits = Vec::with_capacity(flat.len() * 8);
        for byte in flat {
            for s in (0..8).rev() {
                bits.push(((byte >> s) & 1) != 0);
            }
        }
        let read_num = |start: usize, len: usize| -> usize {
            bits[start..start + len].iter().fold(0usize, |acc, &b| (acc << 1) | usize::from(b))
        };
        assert_eq!(read_num(0, 4), 0b0100, "expected byte mode indicator");
        let len_bits = if ver <= 9 { 8 } else { 16 };
        let byte_len = read_num(4, len_bits);
        let mut pos = 4 + len_bits;
        let mut out = Vec::with_capacity(byte_len);
        for _ in 0..byte_len {
            out.push(read_num(pos, 8) as u8);
            pos += 8;
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn encodes_syncyomi_pairing_payload_with_valid_finders() {
        let payload = r#"{"host":"https://sync.example.com","key":"abc123"}"#;
        let qr = encode(payload).unwrap();
        assert!(qr.size >= 29 && qr.size <= 57);
        assert!(qr.get(0, 0));
        assert!(qr.get(6, 0));
        assert!(qr.get(3, 3));
        assert!(qr.get(qr.size - 1, 0));
        assert!(qr.get(0, qr.size - 1));
    }

    #[test]
    fn pairing_uri_and_json_validate_and_round_trip() {
        let empty = PairingConfig { host: "".into(), key: "abc".into(), device_id: "d1".into() };
        assert!(format_pairing_uri(&empty).is_err());
        let empty_key = PairingConfig { host: "https://sync.example.com".into(), key: "  ".into(), device_id: "d1".into() };
        assert!(format_pairing_json(&empty_key).is_err());
        let bad_scheme = PairingConfig { host: "ftp://sync.example.com".into(), key: "abc".into(), device_id: "d1".into() };
        assert!(format_pairing_uri(&bad_scheme).is_err());
        let no_host = PairingConfig { host: "https://".into(), key: "abc".into(), device_id: "d1".into() };
        assert!(format_pairing_uri(&no_host).is_err());

        let cfg = PairingConfig {
            host: "https://[::1]:8282/sync".into(),
            key: "k+1&2=3/4".into(),
            device_id: "kuro-device-9".into(),
        };
        let uri = format_pairing_uri(&cfg).unwrap();
        assert!(uri.starts_with("syncyomi://pair?host="));
        assert_eq!(parse_pairing(&uri).unwrap(), cfg);
        assert_eq!(decode_byte_mode(&encode(&uri).unwrap()), uri);

        let json_str = format_pairing_json(&cfg).unwrap();
        assert_eq!(parse_pairing(&json_str).unwrap(), cfg);

        // Accepts aliases & uri-only JSON wrapper, rejects bad encodings/objects.
        assert_eq!(
            parse_pairing(r#"{"url":"https://sync.example.com/","api_key":"tok","deviceId":"dev2"}"#).unwrap(),
            PairingConfig { host: "https://sync.example.com".into(), key: "tok".into(), device_id: "dev2".into() }
        );
        assert!(parse_pairing(&format!(r#"{{"uri":"{uri}"}}"#)).is_ok());
        assert!(parse_pairing("syncyomi://pair?host=https%3A%2F%2Fa.b&key=%ZZ").is_err());
        assert!(parse_pairing("[]").is_err());
        assert!(parse_pairing("").is_err());
    }

    #[test]
    fn matches_iso_18004_format_and_version_vectors_and_round_trips_all_block_layouts() {
        // Official ISO/IEC 18004 Annex C/D test vectors:
        assert_eq!(format_bits(0), 0x77C4); // ECC L, mask 0
        assert_eq!(version_bits(7), 0x07C94); // Version 7

        let payloads = [
            "hi".to_string(),                                                        // V1 (1 block)
            r#"{"host":"https://sync.example.com","key":"abc123"}"#.to_string(),     // V3 (1 block)
            "k".repeat(120),                                                         // V6 (2 blocks)
            "https://sync.kuroyomi.example/pair?d=".to_string() + &"x".repeat(110),  // V7 (2 blocks + version bits)
            "y".repeat(250),                                                         // V10 (4 blocks, 16-bit length)
        ];
        for p in &payloads {
            let qr = encode(p).unwrap();
            assert_eq!(&decode_byte_mode(&qr), p);
        }
    }

    #[test]
    fn penalty_counts_all_four_iso_rules() {
        // N2: uniform 6x6 grid has 5x5 = 25 2x2 blocks (+75), N1: 12 runs of 6 (+48), N3: 0, N4: 100% dark (+100).
        let dark = vec![true; 36];
        assert_eq!(penalty(&dark, 6), 48 + 75 + 100);
        // N3: finder-like row 10111010000 inside an 11x11 grid triggers +40.
        let mut g = vec![false; 11 * 11];
        for (x, &v) in [true, false, true, true, true, false, true, false, false, false, false].iter().enumerate() {
            g[x] = v;
        }
        let mut g_plain = vec![false; 11 * 11];
        g_plain[..5].fill(true);
        assert!(penalty(&g, 11) >= 40);
        assert!(penalty(&g, 11) > penalty(&g_plain, 11));
    }

    #[test]
    fn parse_pairing_rejects_deeply_nested_uri_json() {
        let nested = r#"{"uri":"{\"uri\":\"{\\\"uri\\\":\\\"{\\\\\\\"uri\\\\\\\":\\\\\\\"syncyomi://pair?host=https://a&key=b\\\\\\\"}\\\"}\"}"}"#;
        assert!(parse_pairing(nested).is_err());
    }

    #[test]
    fn to_rgba_scales_modules_with_quiet_zone_and_crisp_bw_pixels() {
        let qr = encode("hi").unwrap();
        let (w, h, buf) = qr.to_rgba(4, 3);
        let expected = ((qr.size + 8) * 3) as u32;
        assert_eq!((w, h), (expected, expected));
        assert_eq!(buf.len(), (w * h * 4) as usize);
        // Quiet-zone corner is opaque white.
        assert_eq!(&buf[0..4], &[255, 255, 255, 255]);
        // Finder top-left module (0, 0) spans [12..15, 12..15] opaque black.
        let off = ((12 * w + 12) * 4) as usize;
        assert_eq!(&buf[off..off + 4], &[0, 0, 0, 255]);
    }
}

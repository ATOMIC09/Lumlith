//! The RGBA PNG of a map with transparent pixels.

use std::path::Path;

use trace::Image;

/// CRC-32 (the PNG polynomial) of the parts, in order.
fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in parts.iter().copied().flatten() {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                (c >> 1) ^ 0xedb8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// Appends a PNG chunk.
fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

/// Writes `image` with `alpha` (one byte per pixel) as an RGBA8 PNG. The pixel data is stored
/// without compression: `trace` has no RGBA writer and this needs no new dependency; the same
/// image always gives the same bytes. The file at `path` is either complete or not written.
pub(crate) fn write_png_rgba(path: &Path, image: &Image, alpha: &[u8]) -> Result<(), String> {
    let (w, h) = (image.width as usize, image.height as usize);
    if alpha.len() != w * h || image.rgb.len() != w * h * 3 {
        return Err("the alpha does not match the image".to_string());
    }
    // Each scanline: filter byte 0, then RGBA.
    let mut raw = Vec::with_capacity(h * (w * 4 + 1));
    for z in 0..h {
        raw.push(0);
        for x in 0..w {
            let i = z * w + x;
            raw.extend_from_slice(&image.rgb[i * 3..i * 3 + 3]);
            raw.push(alpha[i]);
        }
    }
    // zlib stream of stored blocks.
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    if raw.is_empty() {
        z.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + u32::from(v)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut head = Vec::new();
    head.extend_from_slice(&image.width.to_be_bytes());
    head.extend_from_slice(&image.height.to_be_bytes());
    head.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut png, b"IHDR", &head);
    png_chunk(&mut png, b"IDAT", &z);
    png_chunk(&mut png, b"IEND", &[]);
    write_whole(path, &png)
}

/// Writes `bytes` to `<path>.part` and renames that to `path`. Creates the folder of `path` if it
/// is missing.
fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let failed = |e: String| format!("{}: {e}", path.display());
    let mut name = path
        .file_name()
        .ok_or_else(|| failed("not a file name".to_string()))?
        .to_os_string();
    name.push(".part");
    let part = path.with_file_name(name);
    let done = std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, path));
    if done.is_err() {
        // The write error is the one worth reporting.
        let _ = std::fs::remove_file(&part);
    }
    done.map_err(|e| failed(e.to_string()))
}

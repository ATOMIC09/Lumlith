//! The developer checks of `render`: `--compare` against the CPU and `--reference` against an
//! EXR.

use std::path::Path;

use project::{PngDepth, RenderJob, RenderResult};
use trace::{PathSettings, Tracer};

/// The `--compare` lines of a GPU albedo render; writes the difference image.
pub(crate) fn albedo_text(
    tracer: &Tracer<'_>,
    job: &RenderJob,
    result: &RenderResult,
) -> Result<String, String> {
    let (camera, settings, path) = (&job.camera, &job.settings, &job.outputs.png);
    let (width, height) = (result.image.width, result.image.height);
    let see_through = result
        .see_through
        .as_deref()
        .ok_or("--compare needs the see-through mask")?;
    let cpu = trace::render(tracer, camera, settings)?;
    let pixels = width as usize * height as usize;
    let (mut off_see, mut off_other) = (0usize, 0usize);
    let mut diff = Vec::with_capacity(pixels * 3);
    for (p, seen) in see_through.iter().enumerate().take(pixels) {
        let (a, b) = (
            &cpu.image.rgb[p * 3..p * 3 + 3],
            &result.image.rgb[p * 3..p * 3 + 3],
        );
        let off = a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 2);
        if !off {
            diff.extend(a.iter().map(|c| (u16::from(*c) * 3 / 10) as u8));
        } else if *seen {
            off_see += 1;
            diff.extend([255, 0, 0]);
        } else {
            off_other += 1;
            diff.extend([255, 255, 0]);
        }
    }
    let stem = path.file_stem().map_or_else(
        || "render".to_string(),
        |s| s.to_string_lossy().into_owned(),
    );
    let diff_path = path.with_file_name(format!("{stem}-diff.png"));
    trace::write_png(
        &diff_path,
        &trace::Image {
            width,
            height,
            rgb: diff,
        },
    )?;
    let off = off_see + off_other;
    Ok(format!(
        "cpu_checksum {:016x}
cpu_render_ms  {:.1}
compared {pixels}
off {off}
off_see_through {off_see}
off_other {off_other}
off_other_percent {:.4}
diff  {}
",
        cpu.stats.checksum,
        cpu.stats.render_time.as_secs_f64() * 1000.0,
        off_other as f64 * 100.0 / pixels as f64,
        diff_path.display()
    ))
}

/// The `--compare` lines of a GPU path render; writes the difference and the CPU image.
pub(crate) fn path_text(
    tracer: &Tracer<'_>,
    job: &RenderJob,
    path_settings: &PathSettings,
    result: &RenderResult,
) -> Result<String, String> {
    let (camera, settings, path) = (&job.camera, &job.settings, &job.outputs.png);
    let (width, height) = (result.image.width, result.image.height);
    let pixels = width as usize * height as usize;
    let linear = result
        .linear
        .as_deref()
        .ok_or("--compare needs the linear light")?;
    let write = |file: &Path, image: &trace::Image, rgb16: &[u16]| -> Result<(), String> {
        if job.outputs.depth == PngDepth::Sixteen {
            trace::write_png16(file, width, height, rgb16)
        } else {
            trace::write_png(file, image)
        }
    };
    let cpu = trace::render_path(tracer, camera, settings, path_settings)?;
    let mean = |linear: &[f32]| -> [f64; 3] {
        let mut m = [0f64; 3];
        for p in linear.as_chunks::<3>().0 {
            for (m, v) in m.iter_mut().zip(p) {
                *m += f64::from(*v);
            }
        }
        m.map(|v| v / pixels as f64)
    };
    let (cm, gm) = (mean(&cpu.linear), mean(linear));
    let ratio = [0, 1, 2].map(|k| gm[k] / cm[k]);
    // Blocks of 8 x 8 pixels (the edge ones smaller): the mean of the final 8-bit values.
    let (w, h) = (width as usize, height as usize);
    let (bw, bh) = (w.div_ceil(8), h.div_ceil(8));
    let mut diff = Vec::with_capacity(pixels * 3);
    diff.extend(
        result
            .image
            .rgb
            .iter()
            .map(|c| (u16::from(*c) * 3 / 10) as u8),
    );
    let mut off_blocks = 0usize;
    for by in 0..bh {
        for bx in 0..bw {
            let (x1, y1) = ((bx * 8 + 8).min(w), (by * 8 + 8).min(h));
            let mut sums = [[0u64; 3]; 2];
            for y in by * 8..y1 {
                for x in bx * 8..x1 {
                    let at = (y * w + x) * 3;
                    for (acc, c) in sums[0].iter_mut().zip(&cpu.image.rgb[at..at + 3]) {
                        *acc += u64::from(*c);
                    }
                    for (acc, c) in sums[1].iter_mut().zip(&result.image.rgb[at..at + 3]) {
                        *acc += u64::from(*c);
                    }
                }
            }
            let n = ((x1 - bx * 8) * (y1 - by * 8)) as f64;
            let off = (0..3).any(|k| (sums[0][k] as f64 - sums[1][k] as f64).abs() / n > 4.0);
            if off {
                off_blocks += 1;
                for y in by * 8..y1 {
                    for x in bx * 8..x1 {
                        diff[(y * w + x) * 3] = 255;
                    }
                }
            }
        }
    }
    let stem = path.file_stem().map_or_else(
        || "render".to_string(),
        |s| s.to_string_lossy().into_owned(),
    );
    let diff_path = path.with_file_name(format!("{stem}-diff.png"));
    let cpu_path = path.with_file_name(format!("{stem}-cpu.png"));
    trace::write_png(
        &diff_path,
        &trace::Image {
            width,
            height,
            rgb: diff,
        },
    )?;
    write(&cpu_path, &cpu.image, &cpu.rgb16)?;
    Ok(format!(
        "cpu_checksum {:016x}
cpu_render_ms  {:.1}
cpu_samples_per_second  {:.0}
mean_ratio {:.5} {:.5} {:.5}
rms_vs_cpu {:.6}
blocks {}
blocks_off {off_blocks}
blocks_off_percent {:.4}
diff  {}
cpu_out  {}
",
        cpu.stats.checksum,
        cpu.stats.render_time.as_secs_f64() * 1000.0,
        cpu.stats.samples_per_second,
        ratio[0],
        ratio[1],
        ratio[2],
        rms_diff(linear, &cpu.linear),
        bw * bh,
        off_blocks as f64 * 100.0 / (bw * bh) as f64,
        diff_path.display(),
        cpu_path.display()
    ))
}

/// The root mean square of `a - b` over all values; 0 for no values.
fn rms_diff(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let sum: f64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| (f64::from(*x) - f64::from(*y)).powi(2))
        .sum();
    (sum / n as f64).sqrt()
}

/// The RMS of `linear` (`width * height * 3` values) against the EXR `file` of the same size.
pub(crate) fn rms_vs_reference(
    file: &Path,
    width: u32,
    height: u32,
    linear: &[f32],
) -> Result<f64, String> {
    let (w, h, reference) = read_exr(file)?;
    if (w, h) != (width, height) {
        return Err(format!(
            "{}: the reference is {w}x{h}, the render {width}x{height}",
            file.display()
        ));
    }
    Ok(rms_diff(linear, &reference))
}

/// Reads the red, green and blue channels (32-bit float) of an EXR written by `--exr`: width,
/// height and `width * height * 3` values, rows from the top. It reads scan line and tiled files
/// with no or run-length compression, one level, which is what `trace::write_exr` writes.
fn read_exr(file: &Path) -> Result<(u32, u32, Vec<f32>), String> {
    let bad = |what: &str| format!("{}: not a supported EXR ({what})", file.display());
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if bytes.len() < 8 || bytes[..4] != [0x76, 0x2f, 0x31, 0x01] {
        return Err(bad("no EXR magic"));
    }
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let i32_at = |at: usize| u32_at(at).map(|v| v as i32);
    let c_string = |at: usize| -> Option<(String, usize)> {
        let len = bytes.get(at..)?.iter().position(|b| *b == 0)?;
        Some((
            String::from_utf8_lossy(&bytes[at..at + len]).into_owned(),
            at + len + 1,
        ))
    };
    // The header: attributes up to an empty name.
    let mut at = 8;
    let (mut window, mut compression, mut tiles) = (None, None, None);
    let mut channels: Vec<(String, u32)> = Vec::new();
    loop {
        let (name, next) = c_string(at).ok_or_else(|| bad("header"))?;
        if name.is_empty() {
            at = next;
            break;
        }
        let (_kind, next) = c_string(next).ok_or_else(|| bad("header"))?;
        let size = u32_at(next).ok_or_else(|| bad("header"))? as usize;
        let data = next + 4;
        match name.as_str() {
            "dataWindow" => {
                window = Some([0, 1, 2, 3].map(|k| i32_at(data + 4 * k).unwrap_or(0)));
            }
            "compression" => compression = bytes.get(data).copied(),
            "tiles" => {
                tiles = Some((
                    u32_at(data).ok_or_else(|| bad("tiles"))? as usize,
                    u32_at(data + 4).ok_or_else(|| bad("tiles"))? as usize,
                    bytes.get(data + 8).copied().unwrap_or(0),
                ));
            }
            "channels" => {
                let mut p = data;
                while let Some((cname, n)) = c_string(p) {
                    if cname.is_empty() {
                        break;
                    }
                    channels.push((cname, u32_at(n).ok_or_else(|| bad("channels"))?));
                    p = n + 16;
                }
            }
            _ => {}
        }
        at = data + size;
    }
    let [x0, y0, x1, y1] = window.ok_or_else(|| bad("no data window"))?;
    let (w, h) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
    let compression = compression.ok_or_else(|| bad("no compression"))?;
    if compression > 1 {
        return Err(bad("only no or RLE compression"));
    }
    // Pixel type 2 is 32-bit float; the channels are stored in name order.
    if channels.iter().any(|(_, t)| *t != 2) {
        return Err(bad("only 32-bit float channels"));
    }
    let slot = |name: &str| channels.iter().position(|(n, _)| n == name);
    let (Some(cr), Some(cg), Some(cb)) = (slot("R"), slot("G"), slot("B")) else {
        return Err(bad("no R, G, B channels"));
    };
    let nc = channels.len();
    // The blocks: tiles of the one level, or groups of scan lines.
    let (tw, th, lines) = match tiles {
        Some((tw, th, mode)) => {
            if mode & 15 != 0 {
                return Err(bad("only one level"));
            }
            (tw, th, th)
        }
        None => (w, 1, 1),
    };
    let blocks = if tiles.is_some() {
        w.div_ceil(tw) * h.div_ceil(th)
    } else {
        h
    };
    let mut out = vec![0f32; w * h * 3];
    for i in 0..blocks {
        let offset = bytes
            .get(at + 8 * i..at + 8 * i + 8)
            .ok_or_else(|| bad("offset table"))?;
        let mut p = u64::from_le_bytes(offset.try_into().map_err(|_| bad("offset"))?) as usize;
        let (bx, by, rows_from, cols_from);
        if tiles.is_some() {
            bx = i32_at(p).ok_or_else(|| bad("tile"))? as usize;
            by = i32_at(p + 4).ok_or_else(|| bad("tile"))? as usize;
            p += 16;
            (rows_from, cols_from) = (by * th, bx * tw);
        } else {
            rows_from = (i32_at(p).ok_or_else(|| bad("line"))? - y0) as usize;
            cols_from = 0;
            p += 4;
        }
        let size = u32_at(p).ok_or_else(|| bad("block"))? as usize;
        let data = bytes.get(p + 4..p + 4 + size).ok_or_else(|| bad("block"))?;
        let (cols, rows) = ((w - cols_from).min(tw), (h - rows_from).min(lines));
        let raw_len = cols * rows * nc * 4;
        let raw = if compression == 0 || size == raw_len {
            data.to_vec()
        } else {
            exr_rle(data, raw_len).ok_or_else(|| bad("run-length data"))?
        };
        for row in 0..rows {
            for (c, dest) in [(cr, 0), (cg, 1), (cb, 2)] {
                for col in 0..cols {
                    let at = ((row * nc + c) * cols + col) * 4;
                    let v =
                        f32::from_le_bytes(raw[at..at + 4].try_into().map_err(|_| bad("data"))?);
                    out[((rows_from + row) * w + cols_from + col) * 3 + dest] = v;
                }
            }
        }
    }
    Ok((w as u32, h as u32, out))
}

/// Undoes the run-length coding of an EXR block: the runs, then the byte differences, then the
/// interleaving of the two halves. `None` when the data does not give `len` bytes.
fn exr_rle(data: &[u8], len: usize) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(len);
    let mut i = 0;
    while i < data.len() {
        let count = data[i] as i8;
        i += 1;
        if count < 0 {
            let n = -i32::from(count) as usize;
            buf.extend_from_slice(data.get(i..i + n)?);
            i += n;
        } else {
            let value = *data.get(i)?;
            i += 1;
            buf.extend(std::iter::repeat_n(value, count as usize + 1));
        }
    }
    if buf.len() != len {
        return None;
    }
    for t in 1..len {
        buf[t] = buf[t - 1].wrapping_add(buf[t]).wrapping_sub(128);
    }
    let half = len.div_ceil(2);
    let mut out = vec![0u8; len];
    for t in 0..len {
        out[t] = if t % 2 == 0 {
            buf[t / 2]
        } else {
            buf[half + t / 2]
        };
    }
    Some(out)
}

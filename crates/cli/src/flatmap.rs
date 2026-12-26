//! `lumlith map`: runs a map job and reports it.

use std::fmt::Write;
use std::path::Path;
use std::time::Instant;

use project::{Device, JobState, MapDrawing, MapJob, OpenWorld, Packs, Tints};
use trace::Image;

/// FNV-1a 64 over `bytes`, continuing from `h`.
pub(crate) fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Compares the GPU image `gpu` with the CPU's `cpu`: pixels where any byte (colour or alpha)
/// differs and the largest byte difference. With any, writes `<out stem>-diff.png`: the CPU image
/// dimmed, the pixels that differ red.
fn compare_images(cpu: &MapDrawing, gpu: &MapDrawing, out: &Path) -> Result<String, String> {
    let (cpu_image, gpu_image) = (&cpu.image, &gpu.image);
    if (cpu_image.width, cpu_image.height) != (gpu_image.width, gpu_image.height)
        || cpu_image.rgb.len() != gpu_image.rgb.len()
        || cpu.alpha.len() != gpu.alpha.len()
    {
        return Err(format!(
            "the CPU image is {}x{} and the GPU image {}x{}",
            cpu_image.width, cpu_image.height, gpu_image.width, gpu_image.height
        ));
    }
    let pixels = cpu_image.width as usize * cpu_image.height as usize;
    let (mut off, mut off_over_1, mut max_diff) = (0usize, 0usize, 0u8);
    let mut diff = Vec::with_capacity(pixels * 3);
    for i in 0..pixels {
        let mut pixel_diff = 0u8;
        for k in 0..3 {
            pixel_diff =
                pixel_diff.max(cpu_image.rgb[i * 3 + k].abs_diff(gpu_image.rgb[i * 3 + k]));
        }
        if !cpu.alpha.is_empty() {
            pixel_diff = pixel_diff.max(cpu.alpha[i].abs_diff(gpu.alpha[i]));
        }
        max_diff = max_diff.max(pixel_diff);
        if pixel_diff > 0 {
            off += 1;
            off_over_1 += usize::from(pixel_diff > 1);
            diff.extend([255, 0, 0]);
        } else {
            diff.extend(
                cpu_image.rgb[i * 3..i * 3 + 3]
                    .iter()
                    .map(|c| (u16::from(*c) * 3 / 10) as u8),
            );
        }
    }
    let mut text = format!(
        "cpu_draw_s  {:.2}
compared {pixels}
off {off}
max_diff {max_diff}
off_over_1 {off_over_1}
",
        cpu.draw.as_secs_f64()
    );
    if off > 0 {
        let stem = out
            .file_stem()
            .map_or_else(|| "map".to_string(), |s| s.to_string_lossy().into_owned());
        let path = out.with_file_name(format!("{stem}-diff.png"));
        trace::write_png(
            &path,
            &Image {
                width: cpu_image.width,
                height: cpu_image.height,
                rgb: diff,
            },
        )?;
        writeln!(text, "diff  {}", path.display()).unwrap();
    }
    Ok(text)
}

/// The text of a failed map job, naming the options that help.
pub(crate) fn job_error(e: project::Error) -> String {
    match e {
        project::Error::ImageTooLarge { .. } => {
            format!(
                "{e}. Use a smaller --area, fewer --pixels-per-block or more --blocks-per-pixel"
            )
        }
        e => e.to_string(),
    }
}

/// The line of the blocks without files: how many kinds, and which, the most common first.
pub(crate) fn missing_line(missing: &[(String, u64)]) -> String {
    let mut line = format!("missing_blocks  {}", missing.len());
    for (i, (name, _)) in missing.iter().enumerate() {
        let gap = if i == 0 { "  " } else { " " };
        line = line + gap + name;
    }
    line
}

/// Refuses a scale or an area that cannot be drawn, naming the option.
pub(crate) fn check_options(job: &MapJob) -> Result<(), String> {
    if ![1, 2, 4, 8, 16, 32, 64, 128, 256].contains(&job.pixels_per_block) {
        return Err("--pixels-per-block must be 1, 2, 4, 8, 16, 32, 64, 128 or 256".to_string());
    }
    if job.pixels_per_block > 1 && job.blocks_per_pixel > 1 {
        return Err("--pixels-per-block and --blocks-per-pixel cannot both be above 1".to_string());
    }
    if ![1, 2, 4, 8, 16].contains(&job.blocks_per_pixel) {
        return Err("--blocks-per-pixel must be 1, 2, 4, 8 or 16".to_string());
    }
    if job.area.is_some_and(|a| a[2] <= a[0] || a[3] <= a[1]) {
        return Err("--area must have x1 > x0 and z1 > z0".to_string());
    }
    Ok(())
}

/// Draws the map of `job`, writes the PNG to `out` and returns the report text. With `compare`,
/// draws on the CPU too and compares.
pub fn run(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &Tints,
    job: &MapJob,
    compare: bool,
    out: &Path,
) -> Result<String, String> {
    let started = Instant::now();
    check_options(job)?;
    let draw = |job: &MapJob| -> Result<MapDrawing, String> {
        job.draw(opened, packs, biome_tints, &JobState::default())
            .map_err(job_error)?
            // The command line never cancels.
            .ok_or_else(|| "the map was cancelled".to_string())
    };
    let mut result = draw(job)?;
    let mut gpu_text = String::new();
    if let Some(g) = &result.gpu {
        writeln!(gpu_text, "gpu_adapter  {}", g.adapter).unwrap();
        writeln!(gpu_text, "gpu_regions  {}", g.regions).unwrap();
        writeln!(gpu_text, "gpu_looks  {}", g.looks).unwrap();
        writeln!(gpu_text, "gpu_look_bytes  {}", g.look_bytes).unwrap();
        if let Some(bytes) = g.tint_bytes_per_region {
            writeln!(gpu_text, "gpu_tint_bytes_per_region  {bytes}").unwrap();
        }
        writeln!(
            gpu_text,
            "gpu_upload_ms  {:.1}",
            g.upload.as_secs_f64() * 1000.0
        )
        .unwrap();
        writeln!(
            gpu_text,
            "gpu_draw_ms  {:.1}",
            g.draw.as_secs_f64() * 1000.0
        )
        .unwrap();
    }
    if compare {
        let cpu = draw(&MapJob {
            device: Device::Cpu,
            ..job.clone()
        })?;
        // The icon counts reported are those of both draws.
        result.icons_cached += cpu.icons_cached;
        result.icons_made += cpu.icons_made;
        gpu_text.push_str(&compare_images(&cpu, &result, out)?);
    }

    let image = &result.image;
    let image_sum = fnv(
        fnv(
            fnv(0xcbf2_9ce4_8422_2325, &image.width.to_le_bytes()),
            &image.height.to_le_bytes(),
        ),
        &image.rgb,
    );
    result.write_png(out).map_err(job_error)?;
    let total = started.elapsed();

    let secs = |d: std::time::Duration| d.as_secs_f64();
    let mut text = String::new();
    let area = result.area;
    writeln!(
        text,
        "area  {} {} {} {}",
        area[0], area[1], area[2], area[3]
    )
    .unwrap();
    writeln!(text, "blocks_per_pixel  {}", job.blocks_per_pixel).unwrap();
    writeln!(text, "pixels_per_block  {}", job.pixels_per_block).unwrap();
    if let Some(s) = &job.shade {
        writeln!(
            text,
            "sun  azimuth {} altitude {}  water_depth {}",
            s.azimuth, s.altitude, s.water_depth
        )
        .unwrap();
        writeln!(text, "shade_s  {:.2}", secs(result.shade)).unwrap();
    }
    writeln!(text, "regions  {}", result.regions).unwrap();
    writeln!(text, "regions_scanned  {}", result.scanned).unwrap();
    writeln!(text, "regions_loaded  {}", result.loaded).unwrap();
    writeln!(text, "region_reads  {}", result.reads).unwrap();
    writeln!(text, "icons_cached  {}", result.icons_cached).unwrap();
    writeln!(text, "icons_made  {}", result.icons_made).unwrap();
    writeln!(text, "chunks  {}", result.chunks).unwrap();
    writeln!(text, "cache_bytes  {}", result.cache_bytes).unwrap();
    writeln!(
        text,
        "cache_bytes_per_chunk  {:.1}",
        result.cache_bytes as f64 / result.chunks.max(1) as f64
    )
    .unwrap();
    writeln!(text, "scan_s  {:.2}", secs(result.scan)).unwrap();
    writeln!(text, "load_s  {:.2}", secs(result.load)).unwrap();
    writeln!(text, "resolve_icons_s  {:.2}", secs(result.resolve)).unwrap();
    writeln!(text, "draw_s  {:.2}", secs(result.draw)).unwrap();
    writeln!(text, "columns  {}", result.columns).unwrap();
    writeln!(text, "empty_columns  {}", result.empty_columns).unwrap();
    writeln!(text, "fallback_columns  {}", result.fallback_columns).unwrap();
    writeln!(text, "tilted_columns  {}", result.tilted_columns).unwrap();
    writeln!(text, "{}", missing_line(&result.missing_blocks)).unwrap();
    writeln!(
        text,
        "draw_s_per_million_columns  {:.3}",
        secs(result.draw) / (result.columns.max(1) as f64 / 1e6)
    )
    .unwrap();
    writeln!(text, "total_s  {:.2}", secs(total)).unwrap();
    writeln!(text, "image  {}x{}", image.width, image.height).unwrap();
    writeln!(text, "image_checksum  {image_sum:016x}").unwrap();
    writeln!(text, "columns_checksum  {:016x}", result.columns_checksum).unwrap();
    text.push_str(&gpu_text);
    writeln!(text, "out  {}", out.display()).unwrap();
    if job.biome_colours {
        writeln!(text, "biome  name  columns").unwrap();
        for &(id, n) in &result.biome_columns {
            let label = if id == map::NO_BIOME {
                "none".to_string()
            } else {
                id.to_string()
            };
            let name = packs.biome_identifier(i32::from(id)).unwrap_or("unknown");
            let name = if id == map::NO_BIOME { "-" } else { name };
            writeln!(text, "{label}  {name}  {n}").unwrap();
        }
    }
    Ok(text)
}

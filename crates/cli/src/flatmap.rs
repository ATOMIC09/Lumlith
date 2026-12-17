//! `chunkray map`: draws a flat colour map from the region cache.

use std::fmt::Write;
use std::path::PathBuf;
use std::time::Instant;

use bedrock::packs::PackStack;
use bedrock::tints::BiomeTints;
use blocks::Registry;
use blocks::surface::TintColours;
use map::{BiomeSource, FlatRequest, RegionCache};
use trace::Image;
use world::{Dimension, WorldSource};

use crate::map_models::BedrockMap;

/// The sun and water of a shaded map.
pub struct Shade {
    /// Compass degrees: 0 north, 90 east.
    pub azimuth: f64,
    /// Degrees above the horizon, above 0 and at most 90.
    pub altitude: f64,
    pub water_depth: bool,
}

/// Drawing on the GPU.
pub struct GpuOptions {
    /// The adapter whose name contains this text; `None` for the best real GPU.
    pub adapter: Option<String>,
    /// Also draw on the CPU and compare.
    pub compare: bool,
}

/// What to draw.
pub struct Request {
    /// Draw on the GPU instead of the CPU (flat or textured, shaded or not).
    pub gpu: Option<GpuOptions>,
    /// `None` for the plain map.
    pub shade: Option<Shade>,
    /// One flat colour per biome id.
    pub biome_colours: bool,
    /// What empty columns are drawn as.
    pub empty: map::Empty,
    pub dim: Dimension,
    /// Where each column scan starts.
    pub start: map::ScanStart,
    /// The block area (x0, z0, x1, z1), max exclusive; `None` for the whole dimension.
    pub area: Option<[i32; 4]>,
    pub blocks_per_pixel: usize,
    pub pixels_per_block: usize,
    /// Where the cache files go; `None` for no cache.
    pub cache_dir: Option<PathBuf>,
    pub threads: Option<usize>,
    pub out: PathBuf,
}

/// The largest image drawn, in pixels.
const MAX_PIXELS: u64 = 400_000_000;

/// FNV-1a 64 over `bytes`, continuing from `h`.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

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
/// image always gives the same bytes.
fn write_png_rgba(path: &std::path::Path, image: &Image, alpha: &[u8]) -> Result<(), String> {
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
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, png).map_err(|e| format!("{}: {e}", path.display()))
}

/// Compares the GPU image `gpu` with the CPU's `cpu`: pixels where any byte (colour or alpha)
/// differs and the largest byte difference. With any, writes `<out stem>-diff.png`: the CPU image
/// dimmed, the pixels that differ red.
fn compare_images(
    cpu: &map::FlatMap,
    gpu: &map::FlatMap,
    out: &std::path::Path,
) -> Result<String, String> {
    if (cpu.width, cpu.height) != (gpu.width, gpu.height)
        || cpu.rgb.len() != gpu.rgb.len()
        || cpu.alpha.len() != gpu.alpha.len()
    {
        return Err(format!(
            "the CPU image is {}x{} and the GPU image {}x{}",
            cpu.width, cpu.height, gpu.width, gpu.height
        ));
    }
    let pixels = cpu.width * cpu.height;
    let (mut off, mut off_over_1, mut max_diff) = (0usize, 0usize, 0u8);
    let mut diff = Vec::with_capacity(pixels * 3);
    for i in 0..pixels {
        let mut pixel_diff = 0u8;
        for k in 0..3 {
            pixel_diff = pixel_diff.max(cpu.rgb[i * 3 + k].abs_diff(gpu.rgb[i * 3 + k]));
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
                cpu.rgb[i * 3..i * 3 + 3]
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
                width: cpu.width as u32,
                height: cpu.height as u32,
                rgb: diff,
            },
        )?;
        writeln!(text, "diff  {}", path.display()).unwrap();
    }
    Ok(text)
}

/// The colours of a biome as the GPU scene takes them.
fn biome_colours(t: &TintColours) -> gpu::BiomeColours {
    gpu::BiomeColours {
        grass: t.grass,
        foliage: t.foliage,
        dry_foliage: t.dry_foliage,
        water: t.water,
        water_coverage: t.water_coverage,
    }
}

/// Draws the map, writes the PNG and returns the report text. With `column_tints`, each column
/// is tinted from the biomes around it; otherwise every column uses `tints`.
pub fn run(
    source: &dyn WorldSource,
    stack: &PackStack,
    tints: TintColours,
    (biomes, column_tints): (Option<&dyn BiomeSource>, Option<&BiomeTints>),
    request: &Request,
) -> Result<String, String> {
    let started = Instant::now();
    if ![1, 2, 4, 8, 16].contains(&request.pixels_per_block) {
        return Err("--pixels-per-block must be 1, 2, 4, 8 or 16".to_string());
    }
    if request.pixels_per_block > 1 && request.blocks_per_pixel > 1 {
        return Err("--pixels-per-block and --blocks-per-pixel cannot both be above 1".to_string());
    }
    if ![1, 2, 4, 8, 16].contains(&request.blocks_per_pixel) {
        return Err("--blocks-per-pixel must be 1, 2, 4, 8 or 16".to_string());
    }
    let area = match request.area {
        Some(a) => a,
        None => {
            let b = source
                .bounds(request.dim)
                .map_err(|e| e.to_string())?
                .ok_or("the dimension has no chunks")?;
            [
                b.min.x * 16,
                b.min.z * 16,
                (b.max.x + 1) * 16,
                (b.max.z + 1) * 16,
            ]
        }
    };
    if area[2] <= area[0] || area[3] <= area[1] {
        return Err("--area must have x1 > x0 and z1 > z0".to_string());
    }
    let image_pixels = {
        let (w, h) = (
            (area[2] - area[0]) as u64 * request.pixels_per_block as u64,
            (area[3] - area[1]) as u64 * request.pixels_per_block as u64,
        );
        w.div_ceil(request.blocks_per_pixel as u64) * h.div_ceil(request.blocks_per_pixel as u64)
    };
    if image_pixels > MAX_PIXELS {
        return Err(format!(
            "the image would have {image_pixels} pixels; the limit is {MAX_PIXELS}. Use a smaller --area, fewer --pixels-per-block or more --blocks-per-pixel"
        ));
    }
    // A source without a stamp cannot say when its data changed: no cache.
    let cache = match (&request.cache_dir, source.stamp()) {
        (Some(dir), Some(stamp)) => Some(RegionCache::new(dir.clone(), stamp, request.start)),
        _ => None,
    };
    let draw = FlatRequest {
        dim: request.dim,
        start: request.start,
        area,
        blocks_per_pixel: request.blocks_per_pixel,
        pixels_per_block: request.pixels_per_block,
        shade: request.shade.as_ref().map(|s| map::ShadeOptions {
            sun: trace::sun_at_angles(s.azimuth, s.altitude),
            water_depth: s.water_depth,
        }),
        biome_colours: request.biome_colours,
        column_tints: column_tints.is_some() && biomes.is_some(),
        empty: request.empty,
    };
    let result = map::with_threads(request.threads, || {
        let mut registry = Registry::new();
        let mut models = BedrockMap::new(stack, &mut registry, tints, biomes);
        if let Some(b) = column_tints {
            models = models.with_biome_tints(b);
        }
        // The icons are kept beside the region cache, when there is one.
        if let (Some(dir), Some(_)) = (&request.cache_dir, &cache) {
            models = models.with_icon_cache(dir.join("icons.bin"));
        }
        let mut scene = gpu::MapScene::new();
        let mut scene_error = None;
        let (drawn, cpu) = match &request.gpu {
            None => (
                map::draw_flat(source, &draw, &mut models, cache.as_ref()),
                None,
            ),
            Some(g) => {
                // The regions are loaded in the CPU's order and handed to the GPU scene.
                let loaded = map::load_flat_regions(
                    source,
                    &draw,
                    &mut models,
                    cache.as_ref(),
                    &mut |loaded, models| {
                        if scene_error.is_some() {
                            return;
                        }
                        scene_error = if draw.column_tints {
                            // The GPU blends the tints from the biome ids and their colours.
                            scene.set_default_colours(biome_colours(&models.default_colours()));
                            let ids =
                                map::region_biome_ids(loaded.columns.region, loaded.biome_ids);
                            let colours =
                                |id: u16| models.biome_colours(id).map(|c| biome_colours(&c));
                            scene.add_tinted_region(
                                loaded.columns,
                                loaded.looks,
                                loaded.grid,
                                &gpu::TintInput {
                                    ids: &ids,
                                    colours: &colours,
                                },
                            )
                        } else {
                            match loaded.grid {
                                Some(grid) => {
                                    scene.add_shaded_region(loaded.columns, loaded.looks, grid)
                                }
                                None => scene.add_region(loaded.columns, loaded.looks),
                            }
                        }
                        .err();
                    },
                );
                let cpu = g
                    .compare
                    .then(|| map::draw_flat(source, &draw, &mut models, cache.as_ref()));
                (loaded, cpu)
            }
        };
        let saved = models.save_icons().map_err(|e| format!("icon cache: {e}"));
        (
            drawn,
            cpu,
            (scene, scene_error),
            saved,
            models.icon_counts(),
        )
    })?;
    let (drawn, cpu, (scene, scene_error), saved, (icons_cached, icons_made)) = result;
    saved?;
    let mut result = drawn.map_err(|e| e.to_string())?;
    let cpu = cpu.map(|c| c.map_err(|e| e.to_string())).transpose()?;
    let mut gpu_text = String::new();
    if let Some(g) = &request.gpu {
        if let Some(e) = scene_error {
            return Err(e);
        }
        let device = gpu::Gpu::open(g.adapter.as_deref())?;
        let image = gpu::draw_map(
            &device,
            &gpu::MapRequest {
                area,
                blocks_per_pixel: request.blocks_per_pixel,
                pixels_per_block: request.pixels_per_block,
                empty: request.empty,
                shade: draw.shade,
            },
            &scene,
        )?;
        result.draw = image.upload + image.draw;
        result.width = image.width;
        result.height = image.height;
        result.rgb = image.rgb;
        result.alpha = image.alpha;
        writeln!(gpu_text, "gpu_adapter  {}", device.adapter.get_info().name).unwrap();
        writeln!(gpu_text, "gpu_regions  {}", scene.regions()).unwrap();
        writeln!(gpu_text, "gpu_looks  {}", scene.looks()).unwrap();
        writeln!(gpu_text, "gpu_look_bytes  {}", image.look_bytes).unwrap();
        if draw.column_tints {
            writeln!(
                gpu_text,
                "gpu_tint_bytes_per_region  {}",
                image.tint_bytes / scene.regions().max(1) as u64
            )
            .unwrap();
        }
        writeln!(
            gpu_text,
            "gpu_upload_ms  {:.1}",
            image.upload.as_secs_f64() * 1000.0
        )
        .unwrap();
        writeln!(
            gpu_text,
            "gpu_draw_ms  {:.1}",
            image.draw.as_secs_f64() * 1000.0
        )
        .unwrap();
        if let Some(cpu) = &cpu {
            gpu_text.push_str(&compare_images(cpu, &result, &request.out)?);
        }
    }

    let image = Image {
        width: result.width as u32,
        height: result.height as u32,
        rgb: result.rgb,
    };
    let alpha = result.alpha;
    let image_sum = fnv(
        fnv(
            fnv(0xcbf2_9ce4_8422_2325, &image.width.to_le_bytes()),
            &image.height.to_le_bytes(),
        ),
        &image.rgb,
    );
    if alpha.is_empty() {
        trace::write_png(&request.out, &image)?;
    } else {
        write_png_rgba(&request.out, &image, &alpha)?;
    }
    let total = started.elapsed();

    let secs = |d: std::time::Duration| d.as_secs_f64();
    let mut text = String::new();
    writeln!(
        text,
        "area  {} {} {} {}",
        area[0], area[1], area[2], area[3]
    )
    .unwrap();
    writeln!(text, "blocks_per_pixel  {}", request.blocks_per_pixel).unwrap();
    writeln!(text, "pixels_per_block  {}", request.pixels_per_block).unwrap();
    if let Some(s) = &request.shade {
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
    writeln!(text, "icons_cached  {icons_cached}").unwrap();
    writeln!(text, "icons_made  {icons_made}").unwrap();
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
    writeln!(text, "out  {}", request.out.display()).unwrap();
    if request.biome_colours {
        writeln!(text, "biome  name  columns").unwrap();
        for &(id, n) in &result.biome_columns {
            let label = if id == map::NO_BIOME {
                "none".to_string()
            } else {
                id.to_string()
            };
            let name = bedrock::biome_names::biome_name(i32::from(id)).unwrap_or("unknown");
            let name = if id == map::NO_BIOME { "-" } else { name };
            writeln!(text, "{label}  {name}  {n}").unwrap();
        }
    }
    Ok(text)
}

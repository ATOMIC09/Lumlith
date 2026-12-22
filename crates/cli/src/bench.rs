//! `render --bench`: measures the GPU path tracer on the view instead of writing an image.

use std::fmt::Write;
use std::path::PathBuf;

use gpu::bench::{CaseTime, Counts, FIELD_COUNT, FIELDS, Pipeline, TimeCase, VariantTime};
use project::LoadedScene;
use trace::{Camera, PathSettings, Settings};

use crate::{Options, write_file};

/// Samples per pixel of `--bench counts` without `--samples`.
const COUNT_SAMPLES: u32 = 2;

/// Runs `--bench <what>`, writes the table to the output file and returns it.
pub(crate) fn bench_command(
    what: &str,
    loaded: &LoadedScene,
    camera: &Camera,
    settings: &Settings,
    path: &PathSettings,
    opts: &Options,
) -> Result<String, String> {
    let mut tracer = loaded.tracer();
    if opts.no_aim {
        tracer.set_aimed_rays(false);
    }
    let words = tracer.pack()?;
    let device = gpu::Gpu::open(opts.adapter.as_deref())?;
    let mut scene = gpu::GpuScene::new(&device, &words)?;
    scene.set_aimed_rays(!opts.no_aim);
    let params = gpu::CameraParams::new(camera, scene.box_min());
    let mut text = format!(
        "gpu_adapter\t{}\nsize\t{}x{}\n",
        device.adapter.get_info().name,
        camera.width,
        camera.height
    );
    if what == "counts" {
        let settings = Settings {
            samples: opts.samples.unwrap_or(COUNT_SAMPLES),
            ..*settings
        };
        let counts = gpu::bench::count(&scene, &params, &settings, path)?;
        let _ = writeln!(text, "samples\t{}", settings.samples);
        counts_table(&mut text, &counts);
    } else if what == "variants" {
        let rows = gpu::bench::run_variants(&mut scene, &params, settings.seed, path)?;
        variants_table(&mut text, &rows);
    } else {
        let production = gpu::bench::production_pipeline(&scene)?;
        let times =
            gpu::bench::time_cases(&scene, &params, settings.seed, &cases(production, path))?;
        times_table(&mut text, &times);
    }
    let out = opts
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("out/bench-{what}.tsv")));
    write_file(&out, &text)?;
    Ok(text)
}

/// The cases of `--bench times`; they differ only in uniform values.
fn cases<'a>(pipeline: &'a Pipeline, path: &PathSettings) -> Vec<TimeCase<'a>> {
    let mut out = Vec::new();
    let mut add = |name: String, depth: u32, aimed: bool, sun_rays: bool| {
        out.push(TimeCase {
            name,
            pipeline,
            path: PathSettings { depth, ..*path },
            aimed,
            sun_rays,
        });
    };
    for depth in 0..=5 {
        add(format!("aim_depth{depth}"), depth, true, true);
    }
    for depth in 0..=5 {
        add(format!("noaim_depth{depth}"), depth, false, true);
    }
    for depth in [0, 5] {
        add(format!("noaim_nosun_depth{depth}"), depth, false, false);
    }
    out
}

fn counts_table(text: &mut String, counts: &Counts) {
    let _ = write!(text, "sums_equal\t{}\nbounce\tkind", counts.sums_equal);
    for name in FIELDS {
        let _ = write!(text, "\t{name}");
    }
    // The means per walk of the fields 1 to 5.
    text.push_str("\talive");
    for name in &FIELDS[1..6] {
        let _ = write!(text, "\t{name}_per_walk");
    }
    text.push_str("\tlane_use\n");
    for row in &counts.rows {
        let bounce = row.bounce.map_or("total".to_string(), |b| b.to_string());
        let _ = write!(text, "{bounce}\t{}", row.kind);
        let totals: [u64; FIELD_COUNT] = row.totals;
        for v in totals {
            let _ = write!(text, "\t{v}");
        }
        let _ = write!(text, "\t{:.4}", row.alive);
        for v in &totals[1..6] {
            if totals[0] == 0 {
                text.push_str("\t-");
            } else {
                let _ = write!(text, "\t{:.3}", *v as f64 / totals[0] as f64);
            }
        }
        match row.lane_use {
            Some(u) => {
                let _ = writeln!(text, "\t{u:.4}");
            }
            None => text.push_str("\t-\n"),
        }
    }
}

fn variants_table(text: &mut String, rows: &[VariantTime]) {
    text.push_str(
        "case\tbase\tsame_paths\tsums_equal\tsamples_per_batch\tmedian_ms\tmin_ms\tmax_ms\tratio\tratio_min\tratio_max\n",
    );
    for r in rows {
        let _ = writeln!(
            text,
            "{}\t{}\t{}\t{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}",
            r.name,
            r.base,
            r.same_paths,
            r.sums_equal,
            r.batch,
            r.median_ms,
            r.min_ms,
            r.max_ms,
            r.ratio,
            r.ratio_min,
            r.ratio_max
        );
    }
}

fn times_table(text: &mut String, times: &[CaseTime]) {
    text.push_str("case\tsamples_per_batch\tmedian_ms\tmin_ms\tmax_ms\tmsamples_per_second\n");
    for t in times {
        let _ = writeln!(
            text,
            "{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{:.2}",
            t.name, t.batch, t.median_ms, t.min_ms, t.max_ms, t.msamples_per_second
        );
    }
}

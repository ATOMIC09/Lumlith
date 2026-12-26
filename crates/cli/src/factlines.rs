//! What `lumlith info` says of a world beyond its chunks: the lines of a problem report.

use std::time::Instant;

use project::{JobState, OpenWorld};

use crate::{Options, error_text, folders};

/// The report of `opened`, with the counts and their time when `--count` asks for them.
pub(crate) fn facts(opened: &OpenWorld, opts: &Options) -> Result<String, String> {
    // The synthetic world has no facts; only its counts are worth a report.
    if opened.edition().is_none() && !opts.count {
        return Ok(String::new());
    }
    let facts = opened.facts();
    // Without the game's files there is no line for what draws the world.
    let textures = folders(opts).packs_for(opened).ok().map(|p| p.textures());
    let mut counted = None;
    let mut time = String::new();
    if opts.count {
        let threads = opts
            .threads
            .filter(|n| *n > 0)
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
        let start = Instant::now();
        counted = opened
            .count(threads, &JobState::default())
            .map_err(error_text)?;
        time = format!(
            "time  count {:.2} s, {threads} threads\n",
            start.elapsed().as_secs_f64()
        );
    }
    let report = facts.report(counted.as_ref(), textures.as_ref(), &[], None);
    Ok(format!("\n{report}\n{time}"))
}

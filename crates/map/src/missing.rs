//! The blocks without files that a region's columns show.

use std::collections::BTreeMap;
use std::sync::Arc;

use scene::missing_names;

use crate::{Look, MapModels, REGION_BLOCKS, RegionColumns};

/// The identifiers of the blocks without files in `region`, each with the columns (of the block
/// `area`, else of the whole region) that show it. `looks` are those of the region's palette.
///
/// A region whose palette has no such look costs one look at the palette.
pub fn missing_blocks(
    region: &RegionColumns,
    looks: &[Arc<Look>],
    models: &mut dyn MapModels,
    area: Option<[i32; 4]>,
) -> Vec<(String, u64)> {
    if !looks.iter().any(|l| l.fallback) {
        return Vec::new();
    }
    let mut names: Vec<&str> = Vec::new();
    // Per palette entry: which of the names it shows.
    let shown: Vec<Vec<usize>> = region
        .palette
        .iter()
        .zip(looks)
        .map(|(entry, look)| {
            if !look.fallback {
                return Vec::new();
            }
            missing_names(models, &entry.layer0, entry.layer1.as_ref())
                .into_iter()
                .map(|name| {
                    names.iter().position(|&n| n == name).unwrap_or_else(|| {
                        names.push(name);
                        names.len() - 1
                    })
                })
                .collect()
        })
        .collect();
    let side = REGION_BLOCKS as i32;
    let (ox, oz) = (region.region.x * side, region.region.z * side);
    let [x0, z0, x1, z1] = area.unwrap_or([ox, oz, ox + side, oz + side]);
    let mut columns = vec![0u64; names.len()];
    // The last column each name was counted in.
    let mut counted = vec![usize::MAX; names.len()];
    for z in z0.max(oz)..z1.min(oz + side) {
        for x in x0.max(ox)..x1.min(ox + side) {
            let (x, z) = ((x - ox) as usize, (z - oz) as usize);
            let at = z * REGION_BLOCKS + x;
            for layer in region.column(x, z) {
                for &name in &shown[layer.palette as usize] {
                    if counted[name] != at {
                        counted[name] = at;
                        columns[name] += 1;
                    }
                }
            }
        }
    }
    names
        .into_iter()
        .zip(columns)
        .filter(|&(_, columns)| columns > 0)
        .map(|(name, columns)| (name.to_string(), columns))
        .collect()
}

/// The counts summed by identifier, the largest first; equal ones by identifier.
pub fn most_common_first(counts: impl IntoIterator<Item = (String, u64)>) -> Vec<(String, u64)> {
    let mut sums: BTreeMap<String, u64> = BTreeMap::new();
    for (name, count) in counts {
        *sums.entry(name).or_default() += count;
    }
    let mut list: Vec<(String, u64)> = sums.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_largest_sum_comes_first() {
        let count = |name: &str, n| (name.to_string(), n);
        let list = most_common_first([count("b", 2), count("c", 3), count("a", 2), count("b", 2)]);
        assert_eq!(list, [count("b", 4), count("c", 3), count("a", 2)]);
    }
}

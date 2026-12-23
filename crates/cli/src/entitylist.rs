//! `chunkray entities`: the block entities and armor stands of a world.

use std::collections::BTreeMap;
use std::time::Instant;

use bedrock::entities::{ArmorStand, BlockBox, BlockEntity, BlockEntityKind, Item, SignSide};
use world::{BlockState, PropValue, WorldSource};

use super::{Options, dimension_name, error_text, folders};

/// The kind armor stands are listed under.
const ARMOR_STAND: &str = "ArmorStand";

/// `text` in quotes on one line: quotes, backslashes and control characters are escaped.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            // Line and paragraph separators break lines in some terminals.
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
                out.extend(c.escape_default())
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn state_text(state: &BlockState) -> String {
    let props: Vec<String> = state
        .properties
        .iter()
        .map(|(key, value)| match value {
            PropValue::Bool(v) => format!("{key}={v}"),
            PropValue::Int(v) => format!("{key}={v}"),
            PropValue::Str(v) => format!("{key}={v}"),
        })
        .collect();
    quoted(&format!("{}[{}]", state.name, props.join(",")))
}

fn item_text(item: &Option<Item>) -> String {
    let Some(i) = item else {
        return "-".to_string();
    };
    let mut out = format!("{} x{}", quoted(&i.name), i.count);
    if i.damage != 0 {
        out.push_str(&format!(" damage {}", i.damage));
    }
    if let Some(b) = &i.block {
        out.push_str(&format!(" block {}", state_text(b)));
    }
    if let Some(id) = i.map_id {
        out.push_str(&format!(" map {id}"));
    }
    if let Some(c) = i.custom_colour {
        out.push_str(&format!(" colour #{c:08X}"));
    }
    if let Some((pattern, material)) = &i.trim {
        out.push_str(&format!(" trim {} {}", quoted(pattern), quoted(material)));
    }
    if i.enchanted {
        out.push_str(" enchanted");
    }
    out
}

fn side_text(side: &SignSide) -> String {
    let lines: Vec<String> = side.lines.iter().map(|l| quoted(l)).collect();
    format!(
        "#{:08X}{} [{}]",
        side.colour,
        if side.glow { " glow" } else { "" },
        lines.join(", ")
    )
}

fn content(kind: &BlockEntityKind) -> String {
    match kind {
        BlockEntityKind::Sign {
            front, back, waxed, ..
        } => format!(
            "front {}  back {}{}",
            side_text(front),
            side_text(back),
            if *waxed { "  waxed" } else { "" }
        ),
        BlockEntityKind::Banner {
            base,
            ominous,
            patterns,
        } => {
            let mut out = format!("base {base}");
            if *ominous {
                out.push_str(" ominous");
            }
            for p in patterns {
                out.push_str(&format!(" {}:{}", quoted(&p.code), p.colour));
            }
            out
        }
        BlockEntityKind::Bed { colour } => format!("colour {colour}"),
        BlockEntityKind::Frame { item, rotation, .. } => {
            format!("item {}  turned {rotation}", item_text(item))
        }
        BlockEntityKind::Shelf { items } => items.each_ref().map(item_text).join(" | "),
        BlockEntityKind::Chest { pair, lead } => match pair {
            Some([x, z]) => format!("pair {x},{z}{}", if *lead { " lead" } else { "" }),
            None => "-".to_string(),
        },
        BlockEntityKind::Skull {
            skull_type,
            rotation,
        } => format!("type {skull_type}  turned {rotation}"),
        BlockEntityKind::DecoratedPot { sherds, item } => {
            let sherds: Vec<String> = sherds.iter().map(|s| quoted(s)).collect();
            format!("sides [{}]  item {}", sherds.join(", "), item_text(item))
        }
        BlockEntityKind::FlowerPot { plant } => {
            plant.as_ref().map_or_else(|| "-".to_string(), state_text)
        }
        BlockEntityKind::Lectern { book } => if *book { "book" } else { "" }.to_string(),
        BlockEntityKind::EnchantTable { turn } => format!("turn {turn}"),
        BlockEntityKind::Other(_) => String::new(),
    }
}

fn stand_text(a: &ArmorStand) -> String {
    format!(
        "yaw {}  pose {}  armor {}  hand {}  off hand {}",
        a.yaw,
        a.pose,
        a.armor.each_ref().map(item_text).join(" | "),
        item_text(&a.main_hand),
        item_text(&a.off_hand)
    )
}

/// Builds the text printed by `chunkray entities`.
pub fn entities_command(spec: &str, opts: &Options) -> Result<String, String> {
    let start = Instant::now();
    let opened = folders(opts).open_world(spec).map_err(error_text)?;
    let Some(world) = opened.bedrock() else {
        return Err("entities needs a Bedrock world".to_string());
    };
    let open_time = start.elapsed().as_secs_f64();
    let (dims, area) = match opts.bbox {
        Some((dim, min, max)) => (vec![dim], BlockBox { min, max }),
        None => (
            opts.dim.map_or_else(|| world.dimensions(), |d| vec![d]),
            BlockBox::ALL,
        ),
    };
    let wanted = |id: &str| {
        opts.kind
            .as_deref()
            .is_none_or(|k| k.eq_ignore_ascii_case(id))
    };
    let list = opts.bbox.is_some() || opts.kind.is_some();

    let read_start = Instant::now();
    let mut counts = BTreeMap::<(&str, String), u64>::new();
    let mut lines = String::new();
    let (mut damaged, mut missing) = (0, 0);
    for dim in dims {
        let name = dimension_name(dim);
        let blocks = world.block_entities(dim, &area);
        let stands = world.armor_stands(dim, &area);
        damaged += blocks.damaged + stands.damaged;
        missing += blocks.missing + stands.missing;
        for BlockEntity { pos, kind } in &blocks.values {
            if !wanted(kind.id()) {
                continue;
            }
            *counts.entry((name, kind.id().to_string())).or_default() += 1;
            if list {
                let [x, y, z] = pos;
                lines.push_str(&format!(
                    "{name} {x},{y},{z}  {}  {}\n",
                    kind.id(),
                    content(kind)
                ));
            }
        }
        for a in stands.values.iter().filter(|_| wanted(ARMOR_STAND)) {
            *counts.entry((name, ARMOR_STAND.to_string())).or_default() += 1;
            if list {
                let [x, y, z] = a.pos;
                lines.push_str(&format!(
                    "{name} {x},{y},{z}  {ARMOR_STAND}  {}\n",
                    stand_text(a)
                ));
            }
        }
    }
    let read_time = read_start.elapsed().as_secs_f64();

    let mut out = lines;
    out.push_str(&format!("world  {spec}\n"));
    for ((dim, kind), n) in &counts {
        out.push_str(&format!("{dim}  {}  {n}\n", quoted(kind)));
    }
    out.push_str(&format!("total  {}\n", counts.values().sum::<u64>()));
    out.push_str(&format!(
        "skipped  {damaged} damaged, {missing} entities listed but not stored\n"
    ));
    out.push_str(&format!(
        "time  open {open_time:.2} s, read {read_time:.2} s\n"
    ));
    Ok(out)
}

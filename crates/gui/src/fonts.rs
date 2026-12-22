//! The system's interface font.

use std::sync::Arc;

use eframe::egui::{
    FontData, FontDefinitions, FontFamily, FontId, FontTweak, epaint::text::VariationCoords,
};
use fontique::{
    Attributes, Collection, CollectionOptions, FontStyle, FontWeight, FontWidth, GenericFamily,
    QueryFamily, QueryStatus, SourceCache,
};

/// Name of the semibold family; the proportional family is the regular one.
pub const SEMIBOLD: &str = "semibold";

/// The regular font at a size.
pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

/// The semibold font at a size.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// Finds the regular and semibold interface fonts of this machine.
pub fn system_fonts() -> Result<FontDefinitions, String> {
    let mut collection = Collection::new(CollectionOptions::default());
    let mut cache = SourceCache::default();
    let regular = find(&mut collection, &mut cache, 400.0);
    let semibold = find(&mut collection, &mut cache, 600.0);
    let (Some(regular), Some(semibold)) = (regular, semibold) else {
        return Err("no interface font is installed on this system".to_string());
    };
    let mut fonts = FontDefinitions::empty();
    fonts
        .font_data
        .insert("regular".to_string(), Arc::new(regular));
    fonts
        .font_data
        .insert(SEMIBOLD.to_string(), Arc::new(semibold));
    let plain = vec!["regular".to_string()];
    fonts
        .families
        .insert(FontFamily::Proportional, plain.clone());
    fonts.families.insert(FontFamily::Monospace, plain);
    fonts.families.insert(
        FontFamily::Name(SEMIBOLD.into()),
        vec![SEMIBOLD.to_string(), "regular".to_string()],
    );
    Ok(fonts)
}

/// The interface font, or else the sans serif one, at a weight.
fn find(collection: &mut Collection, cache: &mut SourceCache, weight: f32) -> Option<FontData> {
    let mut query = collection.query(cache);
    query.set_families([
        QueryFamily::Generic(GenericFamily::SystemUi),
        QueryFamily::Generic(GenericFamily::SansSerif),
    ]);
    query.set_attributes(Attributes::new(
        FontWidth::NORMAL,
        FontStyle::Normal,
        FontWeight::new(weight),
    ));
    let mut found = None;
    query.matches_with(|font| {
        found = Some(font.clone());
        QueryStatus::Stop
    });
    let font = found?;
    // A variable font has to be told the weight.
    let mut coords = VariationCoords::default();
    for (tag, value) in font.synthesis.variation_settings() {
        coords.push(tag.to_be_bytes(), *value);
    }
    let (blob, _) = font.blob.into_raw_parts();
    Some(FontData::from_blob(blob, font.index).tweak(FontTweak {
        coords,
        ..Default::default()
    }))
}

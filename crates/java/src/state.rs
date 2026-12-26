//! Reading a block state's name and properties as text.

use std::borrow::Cow;

use world::{BlockState, PropValue};

/// The name without the game's namespace; a name of another namespace stays whole.
pub(crate) fn short_name(state: &BlockState) -> &str {
    state.name.strip_prefix("minecraft:").unwrap_or(&state.name)
}

/// The value of a property as the game's files write it.
pub(crate) fn property<'a>(state: &'a BlockState, key: &str) -> Option<Cow<'a, str>> {
    let (_, value) = state.properties.iter().find(|(k, _)| k == key)?;
    Some(match value {
        PropValue::Str(s) => Cow::Borrowed(s.as_str()),
        PropValue::Int(n) => Cow::Owned(n.to_string()),
        PropValue::Bool(b) => Cow::Borrowed(if *b { "true" } else { "false" }),
    })
}

/// True when the property is `true`.
pub(crate) fn is_true(state: &BlockState, key: &str) -> bool {
    property(state, key).is_some_and(|v| v == "true")
}

/// The number a property holds, 0 when it is missing or not a number.
pub(crate) fn number(state: &BlockState, key: &str) -> u32 {
    property(state, key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

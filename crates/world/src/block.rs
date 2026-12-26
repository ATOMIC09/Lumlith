/// The value of a block state property.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PropValue {
    Bool(bool),
    Int(i32),
    Str(String),
}

/// The name of an air cell that only shows parts of a block beside it. It holds no block: views
/// give it no name and its neighbours take it for air.
pub const AIR: &str = "lumlith:air";

/// A block name with its properties, sorted by key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockState {
    pub name: String,
    pub properties: Vec<(String, PropValue)>,
}

impl BlockState {
    /// Builds a state; properties are sorted by key so input order does not matter.
    pub fn new(name: impl Into<String>, mut properties: Vec<(String, PropValue)>) -> Self {
        properties.sort_by(|a, b| a.0.cmp(&b.0));
        BlockState {
            name: name.into(),
            properties,
        }
    }

    /// True for `minecraft:air`.
    pub fn is_air(&self) -> bool {
        self.name == "minecraft:air"
    }

    /// True for a cell of [`AIR`], which only shows parts of a block beside it.
    pub fn is_only_parts(&self) -> bool {
        self.name == AIR
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn props(order: bool) -> Vec<(String, PropValue)> {
        let a = ("age".to_string(), PropValue::Int(3));
        let b = ("lit".to_string(), PropValue::Bool(true));
        let c = ("facing".to_string(), PropValue::Str("north".into()));
        if order { vec![a, b, c] } else { vec![c, b, a] }
    }

    #[test]
    fn property_order_does_not_matter() {
        let s1 = BlockState::new("minecraft:test", props(true));
        let s2 = BlockState::new("minecraft:test", props(false));
        assert_eq!(s1, s2);
        let set: HashSet<_> = [s1, s2].into_iter().collect();
        assert_eq!(set.len(), 1);
    }

    #[test]
    fn air_detection() {
        assert!(BlockState::new("minecraft:air", vec![]).is_air());
        assert!(!BlockState::new("minecraft:stone", vec![]).is_air());
    }
}

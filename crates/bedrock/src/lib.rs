//! Read-only reader for Minecraft Bedrock worlds: NBT and `level.dat`.

pub mod level;
pub mod nbt;

pub use level::LevelDat;

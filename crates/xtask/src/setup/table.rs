//! A table of the package as plain data, and the short forms to write one down.

use std::io::{self, Read, Seek, Write};

use msi::{Column, ColumnBuilder, Insert, Package, Value};

/// One table: its name, its columns and its rows.
pub struct Table {
    pub name: &'static str,
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
}

impl Table {
    /// Creates the table in the package and fills it.
    pub fn write<F: Read + Write + Seek>(&self, package: &mut Package<F>) -> io::Result<()> {
        package.create_table(self.name, self.columns.clone())?;
        package.insert_rows(Insert::into(self.name).rows(self.rows.clone()))
    }
}

/// A column of the key that is an identifier.
pub fn key(name: &str) -> Column {
    Column::build(name).primary_key().id_string(72)
}

/// An identifier that is not part of the key.
pub fn id(name: &str) -> Column {
    Column::build(name).id_string(72)
}

/// A column that may be left empty.
pub fn nullable(name: &str) -> ColumnBuilder {
    Column::build(name).nullable()
}

/// A text of any length.
pub fn text(name: &str) -> Column {
    Column::build(name).text_string(0)
}

/// A text that may be left empty.
pub fn optional(name: &str) -> Column {
    nullable(name).text_string(0)
}

/// A small number.
pub fn int(name: &str) -> Column {
    Column::build(name).int16()
}

/// A small number of the key.
pub fn key_int(name: &str) -> Column {
    Column::build(name).primary_key().int16()
}

/// A text value; an empty text stands for no value.
pub fn s(value: impl Into<String>) -> Value {
    let value = value.into();
    if value.is_empty() {
        Value::Null
    } else {
        Value::Str(value)
    }
}

/// A number value.
pub fn n(value: i32) -> Value {
    Value::Int(value)
}

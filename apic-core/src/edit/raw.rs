//! JSON read and written as raw text, for what a contract holds that a typed
//! parse would change: keys apic does not know, and numbers as written.

use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;

/// Members of a JSON object in file order, each as its name and the raw JSON
/// text of its value.
pub type RawMembers = Vec<(String, String)>;

/// A JSON object split into its members, each value a copy of the source text.
#[derive(Default)]
pub(super) struct RawObject(RawMembers);

impl<'de> Deserialize<'de> for RawObject {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Members;

        impl<'de> Visitor<'de> for Members {
            type Value = RawObject;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<RawObject, A::Error> {
                let mut members = Vec::new();
                while let Some((name, value)) = map.next_entry::<String, Box<RawValue>>()? {
                    members.push((name, value.get().to_string()));
                }
                Ok(RawObject(members))
            }
        }

        deserializer.deserialize_map(Members)
    }
}

impl RawObject {
    /// Splits `text`. Text that is not an object has no members: serde also
    /// reads a struct from an array, which has no keys to keep.
    pub(super) fn parse(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }

    /// Removes the member `name` and returns its text.
    pub(super) fn take(&mut self, name: &str) -> Option<String> {
        let i = self.0.iter().position(|(n, _)| n == name)?;
        Some(self.0.remove(i).1)
    }

    /// Removes the array `name` and returns the text of each element.
    pub(super) fn take_items(&mut self, name: &str) -> Vec<String> {
        self.take(name)
            .and_then(|text| serde_json::from_str::<Vec<Box<RawValue>>>(&text).ok())
            .unwrap_or_default()
            .iter()
            .map(|item| item.get().to_string())
            .collect()
    }

    /// The members left once those in `known` are removed.
    pub(super) fn unknown(mut self, known: &[&str]) -> RawMembers {
        self.0.retain(|(name, _)| !known.contains(&name.as_str()));
        self.0
    }
}

/// `text` as a JSON string literal.
pub(super) fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// The text of a JSON object with `known` first, then `extra`. Every value
/// must be valid JSON text.
pub(super) fn object(known: Vec<(&str, String)>, extra: &RawMembers) -> String {
    let members: Vec<String> = known
        .iter()
        .map(|(name, value)| (*name, value))
        .chain(extra.iter().map(|(name, value)| (name.as_str(), value)))
        .map(|(name, value)| format!("{}:{value}", quoted(name)))
        .collect();
    format!("{{{}}}", members.join(","))
}

/// The text of a JSON array. Every item must be valid JSON text.
pub(super) fn array(items: impl IntoIterator<Item = String>) -> String {
    let items: Vec<String> = items.into_iter().collect();
    format!("[{}]", items.join(","))
}

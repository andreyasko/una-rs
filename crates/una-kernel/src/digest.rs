//! What stored digests are made with: a JSON value's keys in one order, and
//! hex.
//!
//! Digests are kept in the database and compared with ones computed later,
//! so what either function answers can't change. Each digest also decides
//! for itself what it sorts: an approval's covers its payload as written
//! and only the tool's input sorted, an app pack's sorts nothing. Making
//! one sort more would change every digest stored before.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{Map, Value};

/// `value` with every object's keys sorted, at every depth: two values that
/// differ only in the order of keys are written the same. Arrays keep their
/// order.
pub fn canonical_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, Value> =
                map.iter().map(|(k, v)| (k, canonical_value(v))).collect();
            let mut out = Map::new();
            for (k, v) in sorted {
                out.insert(k.clone(), v);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical_value).collect()),
        other => other.clone(),
    }
}

/// Two lowercase hex digits a byte.
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn keys_are_sorted_at_every_depth_and_arrays_are_not() {
        let value = json!({ "b": [{ "z": 1, "a": null }, 3, 2], "a": { "y": "é", "B": true } });
        assert_eq!(
            canonical_value(&value).to_string(),
            r#"{"a":{"B":true,"y":"é"},"b":[{"a":null,"z":1},3,2]}"#
        );
    }

    #[test]
    fn hex_keeps_leading_zeros_and_is_lowercase() {
        assert_eq!(hex(&[0, 7, 0x10, 0xab, 0xff]), "000710abff");
        assert_eq!(hex(&[]), "");
    }
}

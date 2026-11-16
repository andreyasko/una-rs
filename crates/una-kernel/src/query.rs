//! Query strings as `serde_urlencoded` reads them, except that a name
//! given more than once fills a list: `where=a&where=b` into a
//! `Vec<String>`, as OpenAPI's `form` style with `explode` sends an array.
//! A name given more than once for a single value is refused rather than
//! one of them silently kept.

use std::collections::HashMap;
use std::fmt;

use serde::de::value::{MapDeserializer, SeqDeserializer, StringDeserializer};
use serde::de::{self, DeserializeOwned, IntoDeserializer, Visitor};
use serde::forward_to_deserialize_any;

/// What went wrong, for the problem's `detail`.
#[derive(Debug)]
pub(crate) struct QueryError(String);

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for QueryError {}

impl de::Error for QueryError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

/// Names and values one query string may have, all told: far more than
/// any route takes, and few enough that reading them costs nothing.
pub(crate) const MAX_PAIRS: usize = 256;

/// Reads `T` from a query string (without its `?`).
pub(crate) fn from_str<T: DeserializeOwned>(query: &str) -> Result<T, QueryError> {
    // Each name once, in the order first given, with all its values.
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (pairs, (name, value)) in form_urlencoded::parse(query.as_bytes()).enumerate() {
        if pairs == MAX_PAIRS {
            return Err(QueryError(format!("more than {MAX_PAIRS} parameters")));
        }
        match index.get(name.as_ref()) {
            Some(&at) => groups[at].1.push(value.into_owned()),
            None => {
                index.insert(name.clone().into_owned(), groups.len());
                groups.push((name.into_owned(), vec![value.into_owned()]));
            }
        }
    }
    let map = MapDeserializer::new(
        groups
            .into_iter()
            .map(|(name, values)| (Part(name), Values { values })),
    );
    T::deserialize(map)
}

/// One name's values.
struct Values {
    values: Vec<String>,
}

impl Values {
    /// The only value, for anything but a list.
    fn one(self) -> Result<Part, QueryError> {
        let mut values = self.values;
        if values.len() == 1 {
            Ok(Part(values.remove(0)))
        } else {
            Err(QueryError(
                "a parameter that takes one value is given more than once".into(),
            ))
        }
    }
}

impl<'de> IntoDeserializer<'de, QueryError> for Values {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

macro_rules! one {
    ($($method:ident)*) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, QueryError> {
            self.one()?.$method(visitor)
        })*
    };
}

impl<'de> de::Deserializer<'de> for Values {
    type Error = QueryError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, QueryError> {
        if self.values.len() == 1 {
            self.one()?.deserialize_any(visitor)
        } else {
            self.deserialize_seq(visitor)
        }
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, QueryError> {
        let mut seq = SeqDeserializer::new(self.values.into_iter().map(Part));
        let value = visitor.visit_seq(&mut seq)?;
        seq.end()?;
        Ok(value)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, QueryError> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, QueryError> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, QueryError> {
        visitor.visit_unit()
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, QueryError> {
        self.one()?.deserialize_enum(name, variants, visitor)
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, QueryError> {
        self.one()?.deserialize_unit_struct(name, visitor)
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, QueryError> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, QueryError> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, QueryError> {
        self.one()?.deserialize_struct(name, fields, visitor)
    }

    one! {
        deserialize_bool deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64
        deserialize_i128 deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64
        deserialize_u128 deserialize_f32 deserialize_f64 deserialize_char deserialize_str
        deserialize_string deserialize_bytes deserialize_byte_buf deserialize_unit
        deserialize_map deserialize_identifier
    }
}

/// One value, read as `serde_urlencoded` reads it: numbers and booleans
/// parsed from the text, enums by their variant's name.
struct Part(String);

impl<'de> IntoDeserializer<'de, QueryError> for Part {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

macro_rules! parse {
    ($($method:ident => $visit:ident,)*) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, QueryError> {
            match self.0.parse() {
                Ok(value) => visitor.$visit(value),
                Err(e) => Err(de::Error::custom(format_args!("`{}`: {e}", self.0))),
            }
        })*
    };
}

impl<'de> de::Deserializer<'de> for Part {
    type Error = QueryError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, QueryError> {
        visitor.visit_string(self.0)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, QueryError> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, QueryError> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, QueryError> {
        let text: StringDeserializer<QueryError> = self.0.into_deserializer();
        de::Deserializer::deserialize_enum(text, name, variants, visitor)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, QueryError> {
        Values {
            values: vec![self.0],
        }
        .deserialize_seq(visitor)
    }

    parse! {
        deserialize_bool => visit_bool,
        deserialize_i8 => visit_i8,
        deserialize_i16 => visit_i16,
        deserialize_i32 => visit_i32,
        deserialize_i64 => visit_i64,
        deserialize_u8 => visit_u8,
        deserialize_u16 => visit_u16,
        deserialize_u32 => visit_u32,
        deserialize_u64 => visit_u64,
        deserialize_f32 => visit_f32,
        deserialize_f64 => visit_f64,
    }

    forward_to_deserialize_any! {
        i128 u128 char str string bytes byte_buf unit unit_struct tuple
        tuple_struct map struct identifier ignored_any
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(rename_all = "lowercase")]
    enum Kind {
        Person,
        Organization,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Params {
        #[serde(default)]
        featured: bool,
        limit: Option<u32>,
        kind: Option<Kind>,
        q: Option<String>,
        #[serde(default, rename = "where")]
        filters: Vec<String>,
    }

    fn read(query: &str) -> Result<Params, String> {
        from_str(query).map_err(|e| e.to_string())
    }

    #[test]
    fn scalars_read_as_serde_urlencoded_reads_them() {
        let params = read("featured=true&limit=5&kind=person&q=a%20b").unwrap();
        assert!(params.featured);
        assert_eq!(params.limit, Some(5));
        assert_eq!(params.kind, Some(Kind::Person));
        assert_eq!(params.q.as_deref(), Some("a b"));
        assert!(params.filters.is_empty());
        assert_eq!(read("").unwrap().limit, None);
        assert!(read("limit=x").is_err());
        assert!(read("limit=-1").is_err());
        assert!(read("kind=group").is_err());
        assert!(read("featured=yes").is_err());
        // Names the struct doesn't have are ignored, however often given.
        assert_eq!(read("other=1&other=2").unwrap().limit, None);
    }

    #[test]
    fn a_repeated_name_fills_a_list_and_is_refused_for_one_value() {
        let params = read("where=gender:eq:2&limit=3&where=birthday:age:20..30").unwrap();
        assert_eq!(params.filters, ["gender:eq:2", "birthday:age:20..30"]);
        assert_eq!(read("where=a").unwrap().filters, ["a"]);
        assert!(read("limit=1&limit=2").is_err());
        assert!(read("q=a&q=b").is_err());
    }

    #[test]
    fn a_query_holds_a_bounded_number_of_parameters() {
        let at_most: String = (0..MAX_PAIRS).map(|i| format!("n{i}=1&")).collect();
        assert!(read(&at_most).is_ok());
        let repeated = "where=a&".repeat(MAX_PAIRS + 1);
        let error = read(&repeated).unwrap_err();
        assert!(error.contains("more than 256"), "{error}");
        // Many distinct names are read in linear time, and refused.
        let started = std::time::Instant::now();
        let many: String = (0..20_000).map(|i| format!("n{i}=1&")).collect();
        assert!(read(&many).is_err());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    }
}

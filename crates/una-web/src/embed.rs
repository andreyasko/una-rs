//! Data a page carries for the app, so its first view needs no request:
//! JSON in `<script type="application/json">`, which runs nothing and so
//! needs no CSP nonce or hash.
//!
//! Inside a script element the HTML parser looks only for `</script` (and
//! `<!--`), never for JSON's own syntax, so a string holding `</script>`
//! would end the element and let what follows run. Every `<` is written
//! as `\u003c`: JSON can only hold one inside a string, where the escape
//! means the same character, so `JSON.parse` reads back exactly the value.

use anyhow::bail;
use serde::Serialize;

/// `value` as JSON that can't close the script element it is put in.
pub fn script_json(value: &impl Serialize) -> serde_json::Result<String> {
    Ok(escape(&serde_json::to_string(value)?))
}

/// `<script type="application/json" id="{id}">…</script>` holding `value`.
/// `id` is letters, digits, `-` and `_`.
pub fn json_script(id: &str, value: &impl Serialize) -> anyhow::Result<String> {
    let plain = !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !plain {
        bail!("{id:?} is not an element id this can write");
    }
    Ok(format!(
        "<script type=\"application/json\" id=\"{id}\">{}</script>",
        script_json(value)?
    ))
}

fn escape(json: &str) -> String {
    json.replace('<', "\\u003c")
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn nothing_in_the_data_can_close_its_element() {
        let value = json!({
            "body_html": "<p>hi</p></script><script>alert(1)</script>",
            "comment": "<!-- x -->",
            "<key>": ["</SCRIPT >", 1, null],
        });
        let html = json_script("una-data", &value).unwrap();
        let inner = html
            .strip_prefix("<script type=\"application/json\" id=\"una-data\">")
            .and_then(|rest| rest.strip_suffix("</script>"))
            .unwrap();
        assert!(!inner.contains('<'), "{inner}");
        assert!(
            !html[..html.len() - "</script>".len()]
                .to_ascii_lowercase()
                .contains("</script")
        );
        // And it reads back as it was.
        let parsed: Value = serde_json::from_str(inner).unwrap();
        assert_eq!(parsed, value);
    }

    #[test]
    fn other_characters_are_left_as_json_writes_them() {
        let value = json!({ "a": "x > y & z", "b": "\u{2028}" });
        assert_eq!(
            script_json(&value).unwrap(),
            serde_json::to_string(&value).unwrap()
        );
    }

    #[test]
    fn an_id_that_would_need_escaping_is_refused() {
        for id in ["", "a\"b", "a b", "a>b"] {
            assert!(json_script(id, &json!(1)).is_err(), "{id:?}");
        }
    }
}

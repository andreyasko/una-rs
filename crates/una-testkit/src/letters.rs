//! Reading a sent email as the program it arrives in does.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use lettre::message::Mailboxes;

/// Whom a message's `header` names, as `(name, address)`: taken from the
/// message as it went out (unfolded, parsed and decoded), so that a name
/// written in a way that makes it an address, or the other way round, shows.
/// Empty when it has no such header; panics when it has it twice.
pub fn mailboxes(raw: &str, header: &str) -> Vec<(String, String)> {
    let head = raw.split("\r\n\r\n").next().unwrap_or_default();
    let head = head.replace("\r\n ", " ").replace("\r\n\t", " ");
    let start = format!("{}:", header.to_ascii_lowercase());
    let values: Vec<&str> = head
        .lines()
        .filter(|line| line.to_ascii_lowercase().starts_with(&start))
        .map(|line| line[start.len()..].trim())
        .collect();
    assert!(values.len() < 2, "`{header}` stands twice: {values:?}");
    let Some(value) = values.first() else {
        return Vec::new();
    };
    assert!(value.is_ascii(), "`{header}` isn't encoded: {value}");
    let parsed: Mailboxes = value.parse().expect("a list of addresses");
    parsed
        .into_iter()
        .map(|m| {
            (
                decoded(m.name.as_deref().unwrap_or("")),
                m.email.to_string(),
            )
        })
        .collect()
}

/// `text` with its encoded words (RFC 2047) read; the space between two of
/// them isn't part of what they say.
fn decoded(text: &str) -> String {
    let mut out = String::new();
    let mut after_encoded = false;
    for (i, word) in text.split(' ').enumerate() {
        let encoded = word
            .strip_prefix("=?utf-8?b?")
            .and_then(|w| w.strip_suffix("?="))
            .map(|w| STANDARD.decode(w).expect("base64"));
        if i > 0 && !(after_encoded && encoded.is_some()) {
            out.push(' ');
        }
        after_encoded = encoded.is_some();
        match encoded {
            Some(bytes) => out.push_str(std::str::from_utf8(&bytes).expect("UTF-8")),
            None => out.push_str(word),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::mailboxes;

    #[test]
    fn a_header_is_read_as_a_mail_program_does() {
        let raw = "To: a@b.example\r\nReply-To: \"Ann \\\"A\\\" B\" <ann@b.example>,\r\n \
                   =?utf-8?b?0JDQvQ==?= =?utf-8?b?0L3QsA==?= <anna@b.example>\r\n\r\nReply-To: no";
        let named = |name: &str, email: &str| (name.to_owned(), email.to_owned());
        assert_eq!(
            mailboxes(raw, "Reply-To"),
            [
                named("Ann \"A\" B", "ann@b.example"),
                named("Анна", "anna@b.example"),
            ]
        );
        assert_eq!(mailboxes(raw, "Cc"), []);
    }
}

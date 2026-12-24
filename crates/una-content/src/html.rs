//! Rich text: a small HTML allowlist for user-written bodies, and the plain
//! text derived from it for search, summaries and reading time.

use std::collections::HashSet;
use std::sync::LazyLock;

use ammonia::Builder;

const TAGS: &[&str] = &[
    "p",
    "br",
    "strong",
    "b",
    "em",
    "i",
    "u",
    "s",
    "del",
    "a",
    "ul",
    "ol",
    "li",
    "blockquote",
    "code",
    "pre",
    "h2",
    "h3",
    "h4",
    "hr",
];
const BLOCK_ENDS: &[&str] = &[
    "</p>",
    "<br>",
    "<br/>",
    "<br />",
    "</li>",
    "</h2>",
    "</h3>",
    "</h4>",
    "</blockquote>",
    "</pre>",
    "<hr>",
];
const WORDS_PER_MINUTE: usize = 220;

static CLEANER: LazyLock<Builder<'static>> = LazyLock::new(|| {
    let mut builder = Builder::empty();
    builder
        .add_tags(TAGS)
        .add_tag_attributes("a", ["href", "title"])
        .url_schemes(HashSet::from(["http", "https", "mailto"]))
        .link_rel(Some("noopener noreferrer nofollow ugc"));
    builder
});

static STRIPPER: LazyLock<Builder<'static>> = LazyLock::new(Builder::empty);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RichText {
    /// Safe to render: only allowlisted tags, attributes and URL schemes.
    pub html: String,
    /// The words, for search, summaries and reading time.
    pub text: String,
}

impl RichText {
    pub fn reading_minutes(&self) -> i16 {
        let words = self.text.split_whitespace().count();
        i16::try_from(words.div_ceil(WORDS_PER_MINUTE).max(1)).unwrap_or(i16::MAX)
    }

    /// The first `max` characters of the text, cut at a word boundary.
    pub fn excerpt(&self, max: usize) -> String {
        if self.text.chars().count() <= max {
            return self.text.clone();
        }
        let cut: String = self.text.chars().take(max).collect();
        let trimmed = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
        format!("{}…", trimmed.trim_end())
    }
}

pub fn sanitize(input: &str) -> RichText {
    let html = CLEANER.clean(input).to_string();
    // Source line breaks are only whitespace in HTML; block ends are lines.
    let mut spaced = html.replace(['\n', '\r', '\t'], " ");
    for end in BLOCK_ENDS {
        spaced = spaced.replace(end, &format!("{end}\n"));
    }
    let stripped = STRIPPER.clean(&spaced).to_string();
    let text = decode_entities(&stripped)
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    RichText { html, text }
}

fn decode_entities(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_formatting_and_drops_everything_dangerous() {
        let dirty = r#"<h2 onclick="x()">Title</h2><p>Hi <strong>there</strong> &amp; <a href="javascript:alert(1)">bad</a>
            <a href="https://una.io" target="_blank">good</a></p><script>alert(1)</script><img src=x onerror=y>
            <iframe src="https://evil"></iframe><p style="color:red">Fish &lt;3 chips</p>"#;
        let rich = sanitize(dirty);
        assert!(
            !rich.html.contains("script")
                && !rich.html.contains("onclick")
                && !rich.html.contains("javascript")
        );
        assert!(
            !rich.html.contains("img")
                && !rich.html.contains("iframe")
                && !rich.html.contains("style")
        );
        assert!(rich.html.contains(
            r#"<a href="https://una.io" rel="noopener noreferrer nofollow ugc">good</a>"#
        ));
        assert_eq!(rich.text, "Title\nHi there & bad good\nFish <3 chips");
    }

    // RUSTSEC-2026-0716: a `set` inside `math` could carry a script URL past
    // ammonia where both tags are allowed. Neither is allowed here.
    #[test]
    fn drops_math_and_set_with_their_urls() {
        assert!(!TAGS.contains(&"math") && !TAGS.contains(&"set"));
        let rich = sanitize(
            r#"<p>Before</p><math><set href="javascript:alert(1)">sum</set></math><p>After</p>"#,
        );
        for gone in ["<math", "<set", "href", "javascript"] {
            assert!(!rich.html.contains(gone), "{gone} is left in {}", rich.html);
        }
        assert!(rich.html.contains("<p>Before</p>") && rich.html.contains("<p>After</p>"));
        assert!(!rich.text.contains("javascript"));
    }

    #[test]
    fn reading_time_and_excerpts() {
        let long = sanitize(&format!("<p>{}</p>", "word ".repeat(500)));
        assert_eq!(long.reading_minutes(), 3);
        assert_eq!(sanitize("<p>short</p>").reading_minutes(), 1);
        assert_eq!(sanitize("<p>one two three four</p>").excerpt(9), "one two…");
    }
}

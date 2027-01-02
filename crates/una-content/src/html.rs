//! Rich text: a small HTML allowlist for user-written bodies, and the plain
//! text derived from it for search, summaries and reading time.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ammonia::Builder;
use html5ever::Attribute;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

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
/// The tags inside a line: an end tag in the wrong place splits them.
const MARKS: &[&str] = &["strong", "b", "em", "i", "u", "s", "del", "a", "code"];
const LINK_REL: &str = "noopener noreferrer nofollow ugc";

/// Dropped with what is in them, up to the body's end if need be.
const CODE: &[&str] = &["script", "style"];
/// Dropped with what is in them: what a page holds for browsers that can't
/// show the tag. Of one that never ends only the tag is dropped, or a word
/// typed as `<title>` would take the rest of a body with it.
const HIDDEN: &[&str] = &[
    "iframe", "noembed", "noframes", "noscript", "title", "template",
];
/// Dropped, but what is in them stands on lines of its own.
#[rustfmt::skip]
const LINES: &[&str] = &[
    "address", "article", "aside", "caption", "center", "dd", "details", "dialog", "dir", "div",
    "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "h1", "h5", "h6", "header",
    "hgroup", "legend", "main", "menu", "nav", "optgroup", "option", "search", "section",
    "summary", "table", "tbody", "tfoot", "thead", "tr",
];
/// Dropped, but what is in them is set apart from its neighbours.
const CELLS: &[&str] = &["td", "th"];

/// Tags open at once, more than anyone nests. The parser looks through the
/// open ones at every tag, so its work would grow with the square of a
/// body's length.
const MAX_DEPTH: usize = 100;
/// What marks carried on into other blocks may add to a short body; a
/// longer one may double.
const CARRIED_AT_LEAST: usize = 1_000;

/// The longest attribute kept, in bytes, far past any address in use.
const MAX_ATTRIBUTE: usize = 10_000;
/// The most attributes of a tag that are read, kept or not. The parser
/// compares each with all before it.
const MAX_ATTRIBUTES: usize = 100;
/// Text is handed on in runs of about this many bytes: the parser's writer
/// reads the rest of a run again at every `&` and every `«` in it.
const TEXT_RUN: usize = 4_000;
/// Ends a run of text, and isn't kept.
const NOTHING: &str = "<!---->";

const WORDS_PER_MINUTE: usize = 220;

static CLEANER: LazyLock<Builder<'static>> = LazyLock::new(|| {
    let mut builder = Builder::empty();
    builder
        .add_tags(TAGS)
        // In place of ammonia's own lists, which an empty builder has.
        .generic_attributes(HashSet::from(["lang", "title"]))
        .tag_attributes(HashMap::new())
        .add_tag_attributes("a", ["href"])
        .add_tag_attributes("ol", ["start"])
        .url_schemes(HashSet::from(["http", "https", "mailto"]))
        .link_rel(Some(LINK_REL));
    builder
});

#[derive(Debug, Clone, Default, PartialEq, Eq)]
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

    /// The first `max` characters of the text, cut at a word boundary, and
    /// an ellipsis.
    pub fn excerpt(&self, max: usize) -> String {
        cut(&self.text, max, char::is_whitespace)
    }
}

/// Whether `summary` is the excerpt of `max` characters made of a body kept
/// as `html`, by [`RichText::excerpt`] or by earlier versions. They cut only
/// at a space, in a text whose lines ended after a block and not before one.
pub fn is_excerpt(html: &str, summary: &str, max: usize) -> bool {
    const ENDED_LINES: &[&str] = &[
        "/p",
        "br",
        "/li",
        "/h2",
        "/h3",
        "/h4",
        "/blockquote",
        "/pre",
        "hr",
    ];
    let earlier = || {
        // They read the kept HTML once more, and a reader drops this mark.
        let html = html.strip_prefix('\u{feff}').unwrap_or(html);
        text_of(html, |tag| ENDED_LINES.contains(&tag))
    };
    summary == cut(&text_of(html, is_line), max, char::is_whitespace)
        || summary == cut(&earlier(), max, |c| c == ' ')
}

/// Whether a tag of sanitized HTML starts a line, as those of all but marks.
fn is_line(tag: &str) -> bool {
    let name = tag.trim_start_matches('/').split(' ').next();
    name.is_none_or(|name| !MARKS.contains(&name))
}

/// The first `max` characters of `text`, cut where `splits` and with an
/// ellipsis if that isn't all of it.
fn cut(text: &str, max: usize, splits: fn(char) -> bool) -> String {
    let Some((end, _)) = text.char_indices().nth(max) else {
        return text.to_owned();
    };
    let start = &text[..end];
    let words = start.rsplit_once(splits).map_or(start, |(head, _)| head);
    format!("{}…", words.trim_end())
}

/// [`sanitize`] for a column that holds `max` characters. `None` when the
/// body is longer, as it was sent or as it would be kept: escapes and links'
/// `rel` make it longer than it came. One sent too long isn't read at all.
pub fn sanitize_within(input: &str, max: usize) -> Option<RichText> {
    let fits = |html: &str| html.chars().count() <= max;
    if !fits(input) {
        return None;
    }
    Some(sanitize(input)).filter(|body| fits(&body.html))
}

pub fn sanitize(input: &str) -> RichText {
    let html = CLEANER.clean(&tidy(input)).to_string();
    let text = text_of(&html, is_line);
    RichText { html, text }
}

/// The words of sanitized HTML, on a new line after each tag that
/// `ends_line`, given as what is between its angle brackets.
fn text_of(html: &str, ends_line: impl Fn(&str) -> bool) -> String {
    // Sanitized HTML has no `<` or `>` but those of its tags. Line breaks in
    // it are only spaces.
    let mut pieces = html.split('<');
    let mut text = pieces.next().unwrap_or_default().replace(['\n', '\r'], " ");
    for piece in pieces {
        let (tag, words) = piece.split_once('>').unwrap_or((piece, ""));
        if ends_line(tag) {
            text.push('\n');
        }
        text.push_str(&words.replace(['\n', '\r'], " "));
    }
    decode_entities(&text)
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The kept tags of `input` and its text, every tag closed where it should
/// be. Left to repair a body by itself, the parser writes every mark left
/// open, attributes and all, again into each block after it: 33 KB became 63
/// MB. A body with nothing to repair comes out as it is. This only bounds
/// the work and keeps words apart: what is safe is decided by [`CLEANER`].
fn tidy(input: &str) -> String {
    let shown = shown(input);
    let read = |split_links| {
        let sink = Tidy(RefCell::new(Body {
            may_carry: input.len().max(CARRIED_AT_LEAST),
            split_links,
            ..Body::default()
        }));
        let tokenizer = Tokenizer::new(sink, TokenizerOpts::default());
        let queue = BufferQueue::default();
        queue.push_back(StrTendril::from_slice(&shown));
        // It stops early only for a sink that runs scripts.
        let _ = tokenizer.feed(&queue);
        tokenizer.end();
        tokenizer.sink.0.into_inner()
    };
    let body = read(false);
    if body.links_cross {
        read(true).html
    } else {
        body.html
    }
}

/// `input` without comments and hidden tags, and with no more attributes
/// than are read. Left in it are only text and whole tags, so the parser
/// finds the same tags as this does.
fn shown(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut shown = String::with_capacity(input.len());
    // Hidden tags with no end in the rest, which is looked for once.
    let mut endless: Vec<&str> = Vec::new();
    let mut from = 0;
    while let Some(at) = input[from..].find('<').map(|i| from + i) {
        shown.push_str(&input[from..at]);
        let rest = &lower[at..];
        if let Some(length) = comment_length(rest) {
            shown.push_str(NOTHING);
            from = at + length;
            continue;
        }
        let name = rest[1..].trim_start_matches('/');
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            shown.push_str("&lt;");
            from = at + 1;
            continue;
        }
        // The parser drops a tag cut short by the end, too.
        let Some(tag) = TagShape::of(rest.as_bytes()) else {
            return shown;
        };
        from = at + tag.length;
        let named = |names: &[&'static str]| names.iter().copied().find(|n| is_tag(name, n));
        let starts = !rest.starts_with("</");
        let Some(hidden) = named(HIDDEN).or_else(|| named(CODE)).filter(|_| starts) else {
            shown.push_str(&input[at..at + tag.read]);
            if tag.read < tag.length {
                shown.push('>');
            }
            continue;
        };
        shown.push_str(NOTHING);
        if endless.contains(&hidden) {
            continue;
        }
        match hidden_length(&lower[from..], hidden, tag.ends_itself) {
            Some(length) => from += length,
            None if tag.ends_itself => {}
            None if CODE.contains(&hidden) => return shown,
            None => endless.push(hidden),
        }
    }
    shown.push_str(&input[from..]);
    shown
}

/// The bytes of the comment `html` starts with, or of what browsers read as
/// one: a doctype, `<?x>`, `</ >`. One without an end is all of `html`.
fn comment_length(html: &str) -> Option<usize> {
    if let Some(comment) = html.strip_prefix("<!--") {
        return Some(comment_end(comment).map_or(html.len(), |end| "<!--".len() + end));
    }
    let after = html.get(1..)?;
    let odd_end = after
        .strip_prefix('/')
        .and_then(|name| name.chars().next())
        .is_some_and(|c| !c.is_ascii_alphabetic());
    (odd_end || after.starts_with(['!', '?']))
        .then(|| html.find('>').map_or(html.len(), |end| end + 1))
}

/// Where a comment ends, given what follows its `<!--`. Also at `--!>`, and
/// `<!-->` and `<!--->` are whole ones, as in browsers.
pub fn comment_end(comment: &str) -> Option<usize> {
    for whole in [">", "->"] {
        if comment.starts_with(whole) {
            return Some(whole.len());
        }
    }
    let mut from = 0;
    while let Some(at) = comment[from..].find("--").map(|i| from + i) {
        let after = &comment[at + 2..];
        if after.starts_with('>') {
            return Some(at + "-->".len());
        }
        if after.starts_with("!>") {
            return Some(at + "--!>".len());
        }
        from = at + 1;
    }
    None
}

/// Whether the tag whose name starts `html` is a `name`.
fn is_tag(html: &str, name: &str) -> bool {
    html.strip_prefix(name)
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_whitespace() || "/>".contains(c)))
}

/// How far into `html` the end tag is of the `name` that starts right
/// before it. Only templates hold others of their name. A tag that
/// `ends_itself` does so in an SVG and not elsewhere, so an end tag is its
/// own only when no other of its name starts before.
fn hidden_length(html: &str, name: &str, ends_itself: bool) -> Option<usize> {
    let mut open = 1;
    for (at, _) in html.match_indices('<') {
        let tag = &html[at + 1..];
        if tag.strip_prefix('/').is_some_and(|tag| is_tag(tag, name)) {
            open -= 1;
            if open == 0 {
                return Some(at);
            }
        } else if (ends_itself || name == "template") && is_tag(tag, name) {
            if ends_itself {
                return None;
            }
            open += 1;
        }
    }
    None
}

/// Where a tag ends, found as the parser does.
struct TagShape {
    length: usize,
    /// The bytes up to the end of the last attribute that is read.
    read: usize,
    /// It ends in `/>`.
    ends_itself: bool,
}

impl TagShape {
    /// Of the tag `html` starts with. `None` when it has no end.
    fn of(html: &[u8]) -> Option<Self> {
        let space = |b: u8| b.is_ascii_whitespace();
        let skip = |from: usize, skipped: &dyn Fn(u8) -> bool| {
            let length = html[from..].iter().position(|b| !skipped(*b))?;
            Some(from + length)
        };
        let mut at = skip(1, &|b| b == b'/')?;
        at = skip(at, &|b| !space(b) && !b"/>".contains(&b))?;
        let mut read = None;
        for attribute in 0.. {
            let next = skip(at, &|b| space(b) || b == b'/')?;
            if html[next] == b'>' {
                return Some(Self {
                    length: next + 1,
                    read: read.unwrap_or(next + 1),
                    ends_itself: next > at && html[next - 1] == b'/',
                });
            }
            if attribute == MAX_ATTRIBUTES {
                read = Some(at);
            }
            // A `=` in the first place is part of the name.
            at = skip(next + 1, &|b| !space(b) && !b"/>=".contains(&b))?;
            let equals = skip(at, &space)?;
            if html[equals] != b'=' {
                continue;
            }
            let value = skip(equals + 1, &space)?;
            at = match html[value] {
                quote @ (b'"' | b'\'') => skip(value + 1, &|b| b != quote)? + 1,
                _ => skip(value, &|b| !space(b) && b != b'>')?,
            };
        }
        None
    }
}

struct Tidy(RefCell<Body>);

impl TokenSink for Tidy {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut body = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(text) => body.text(&text),
            Token::TagToken(tag) => body.tag(&tag),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// A tag written and not closed yet.
struct Open {
    tag: &'static str,
    /// The tag as written, with its attributes.
    start: String,
    /// A mark whose end came inside a block it holds: it ends after it.
    ended: bool,
}

impl Open {
    fn is_mark(&self) -> bool {
        MARKS.contains(&self.tag)
    }
}

/// What a dropped tag leaves between the words around it.
#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Gap {
    #[default]
    None,
    Space,
    Line,
}

#[derive(Default)]
struct Body {
    html: String,
    open: Vec<Open>,
    /// Marks whose block ended before them, for the words that come next.
    carried: Vec<Open>,
    /// How much of `carried` may still be written, in bytes.
    may_carry: usize,
    /// Tags left out for being nested too deep, which are still to end.
    too_deep: Vec<&'static str>,
    /// Whether a link ended or another started in a block the link holds.
    /// The body is then read again with `split_links`, which writes a link
    /// into the blocks and not around them: it ends where it was ended.
    links_cross: bool,
    split_links: bool,
    /// The bytes of text since a run of it ended.
    run: usize,
    gap: Gap,
    /// Whether the line being written has words.
    words: bool,
}

impl Body {
    fn text(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.go_on();
            self.words = true;
        }
        for c in text.chars() {
            match c {
                '&' => self.html.push_str("&amp;"),
                '<' => self.html.push_str("&lt;"),
                '>' => self.html.push_str("&gt;"),
                c => self.html.push(c),
            }
            self.run += c.len_utf8();
            if self.run > TEXT_RUN {
                self.html.push_str(NOTHING);
                self.run = 0;
            }
        }
    }

    fn tag(&mut self, tag: &Tag) {
        let named = |names: &[&'static str]| names.iter().copied().find(|n| *n == &*tag.name);
        if let Some(kept) = named(TAGS) {
            if tag.kind == TagKind::StartTag {
                self.start(kept, &tag.attrs);
            } else {
                self.end(kept);
            }
        } else if named(LINES).is_some() {
            self.gap = Gap::Line;
        } else if named(CELLS).is_some() {
            self.gap = self.gap.max(Gap::Space);
        }
    }

    fn start(&mut self, tag: &'static str, attributes: &[Attribute]) {
        let start = start_tag(tag, attributes);
        if tag == "br" {
            self.new_line();
            self.html.push_str(&start);
            return;
        }
        if MARKS.contains(&tag) {
            if tag == "a" {
                // No link holds another.
                self.end(tag);
                let leads_nowhere = !start.contains(" href=");
                if self.links_cross || self.split_links && leads_nowhere {
                    return;
                }
            }
            self.go_on();
        } else {
            self.end_for(tag);
            if self.split_links {
                self.split_link();
            }
        }
        if tag != "hr" && self.open.len() >= MAX_DEPTH {
            self.too_deep.push(tag);
            self.leave_out(tag);
            return;
        }
        if !MARKS.contains(&tag) {
            self.new_line();
        }
        self.html.push_str(&start);
        if tag != "hr" {
            self.open.push(Open {
                tag,
                start,
                ended: false,
            });
        }
    }

    /// Closes what the start of the block `tag` ends: a paragraph, the list
    /// item before it, a heading right around it.
    fn end_for(&mut self, tag: &str) {
        if let Some(at) = self.last(|o| o.tag == "p") {
            self.close_from(at);
        }
        if tag == "li"
            && let Some(at) = self.last(|o| !o.is_mark())
            && self.open[at].tag == "li"
        {
            self.close_from(at);
        }
        if is_heading(tag) && self.open.last().is_some_and(|o| is_heading(o.tag)) {
            self.close_from(self.open.len() - 1);
        }
    }

    /// Ends the open link before a block, to go on with its next words.
    fn split_link(&mut self) {
        let Some(at) = self.last(|o| o.tag == "a") else {
            return;
        };
        let start = self.open[at].start.clone();
        self.close_from(at);
        if self.html.ends_with(&format!("{start}</a>")) {
            self.html
                .truncate(self.html.len() - start.len() - "</a>".len());
        }
        let link = Open {
            tag: "a",
            start,
            ended: false,
        };
        self.carried.insert(0, link);
    }

    fn end(&mut self, tag: &'static str) {
        if self.too_deep.last() == Some(&tag) {
            self.too_deep.pop();
            self.leave_out(tag);
        } else if MARKS.contains(&tag) {
            self.end_mark(tag);
        } else if tag == "br" {
            // Browsers read `</br>` as a line break.
            self.start(tag, &[]);
        } else if tag != "hr" {
            self.end_block(tag);
        }
    }

    fn end_mark(&mut self, tag: &str) {
        if let Some(at) = self.carried.iter().rposition(|o| o.tag == tag) {
            self.carried.remove(at);
        } else if let Some(at) = self.last(|o| o.tag == tag && !o.ended) {
            if self.open[at..].iter().all(Open::is_mark) {
                self.close_from(at);
            } else {
                self.open[at].ended = true;
                self.links_cross |= tag == "a";
            }
        }
    }

    fn end_block(&mut self, tag: &str) {
        let at = match tag {
            "li" => self
                .last(|o| ["li", "ul", "ol"].contains(&o.tag))
                .filter(|at| self.open[*at].tag == "li"),
            _ if is_heading(tag) => self.last(|o| is_heading(o.tag)),
            _ => self.last(|o| o.tag == tag),
        };
        self.new_line();
        match at {
            Some(at) => self.close_from(at),
            // Browsers read a `</p>` of no paragraph as an empty one.
            None if tag == "p" => self.html.push_str("<p></p>"),
            None => {}
        }
    }

    fn last(&self, wanted: impl Fn(&Open) -> bool) -> Option<usize> {
        self.open.iter().rposition(wanted)
    }

    /// Closes the tag open at `at` and all in it, whose marks go on after it.
    fn close_from(&mut self, at: usize) {
        self.too_deep.clear();
        let mut cut: Vec<Open> = Vec::new();
        while self.open.len() > at
            && let Some(top) = self.open.pop()
        {
            self.write_end(top.tag);
            let goes_on = top.is_mark() && !top.ended && self.open.len() > at;
            if goes_on && !cut.iter().chain(&self.carried).any(|o| o.tag == top.tag) {
                cut.push(top);
            }
        }
        cut.reverse();
        cut.append(&mut self.carried);
        self.carried = cut;
        while let Some(mark) = self.open.pop_if(|o| o.ended) {
            self.write_end(mark.tag);
        }
    }

    fn write_end(&mut self, tag: &str) {
        self.html.push_str("</");
        self.html.push_str(tag);
        self.html.push('>');
    }

    /// Before more of a line: the gap left by tags that were dropped, and
    /// the marks carried into it.
    fn go_on(&mut self) {
        match std::mem::take(&mut self.gap) {
            Gap::Line if self.words => {
                self.html.push_str("<br>");
                self.words = false;
            }
            Gap::Space if self.words => self.html.push(' '),
            _ => {}
        }
        for mark in std::mem::take(&mut self.carried) {
            let cost = mark.start.len() + if mark.tag == "a" { LINK_REL.len() } else { 0 };
            if cost <= self.may_carry && self.open.len() < MAX_DEPTH {
                self.may_carry -= cost;
                self.html.push_str(&mark.start);
                self.open.push(mark);
            }
        }
    }

    /// A kept tag starts a line here, so the dropped ones needn't.
    fn new_line(&mut self) {
        self.gap = Gap::None;
        self.words = false;
    }

    /// Keeps the words around a tag nested too deep apart, if it was a block.
    fn leave_out(&mut self, tag: &str) {
        if !MARKS.contains(&tag) {
            self.gap = Gap::Line;
        }
    }
}

fn is_heading(tag: &str) -> bool {
    ["h2", "h3", "h4"].contains(&tag)
}

fn start_tag(tag: &str, attributes: &[Attribute]) -> String {
    let mut start = format!("<{tag}");
    for attribute in attributes {
        let name = &*attribute.name.local;
        // As `CLEANER` keeps them.
        let kept = matches!(
            (tag, name),
            (_, "lang" | "title") | ("a", "href") | ("ol", "start")
        );
        if kept && attribute.value.len() <= MAX_ATTRIBUTE {
            let value = attribute.value.replace('&', "&amp;").replace('"', "&quot;");
            start.push_str(&format!(" {name}=\"{value}\""));
        }
    }
    start.push('>');
    start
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
    use proptest::prelude::*;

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
        assert_eq!(TAGS, ALLOWED);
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
        assert_eq!(sanitize("<p>one</p><p>two</p>").excerpt(5), "one…");
    }

    #[test]
    fn a_summary_made_earlier_is_still_the_texts() {
        let made = |body: &str, summary: &str, max| is_excerpt(&sanitize(body).html, summary, max);
        let nested = "<ul><li>one<ul><li>two</li></ul></li></ul><p>three four five</p>";
        assert!(made(nested, &sanitize(nested).excerpt(16), 16));
        // With the words of nested blocks glued, and cut before a line's end.
        assert!(made(nested, "onetwo\nthree…", 16));
        assert!(made("<p>one</p>", "one", 16));
        for own in ["Mine", "one…", "one two", "three four five…"] {
            assert!(!made(nested, own, 16), "{own}");
        }
        // Cut at the last space, however early it was.
        let list = format!("<p>Buy milk</p><ul>{}</ul>", "<li>eggs</li>".repeat(80));
        assert!(made(&list, "Buy…", 280));
        let chinese = format!("<p>Hello 世界</p><p>{}</p>", "今天天气很好。".repeat(60));
        assert!(made(&chinese, "Hello…", 280));
        // An author's own may be the text's start, or all of it.
        let long = format!("<p>{}end.</p>", "word ".repeat(70));
        let teaser = format!("{}…", "word ".repeat(29).trim_end());
        for own in [&teaser, &sanitize(&long).text] {
            assert!(!made(&long, own, 280), "{own}");
        }
        assert!(made(&long, &sanitize(&long).excerpt(280), 280));
        // Kept with a block in a paragraph, as earlier versions could.
        assert!(is_excerpt("<p>a<pre>b c</pre></p>", "ab…", 3));
        assert!(is_excerpt("\u{feff}one two", "one…", 5));
    }

    /// What was pasted or sent with tags that aren't kept reads as it was
    /// laid out, without an empty line for every wrapper.
    #[test]
    fn dropped_blocks_keep_their_words_apart() {
        for (input, html) in [
            ("<div>one</div><div>two</div>", "one<br>two"),
            ("a<div>b</div>c<div>d</div>", "a<br>b<br>c<br>d"),
            (
                "<div><div><p>one</p></div>\n</div><div>two</div>",
                "<p>one</p>\ntwo",
            ),
            ("<h1>Title</h1><p>text</p>", "Title<p>text</p>"),
            (
                "<div><b>a</b></div><div><b>b</b></div>",
                "<b>a</b><br><b>b</b>",
            ),
            (
                "<table><tr><td>a</td><td>b</td></tr><tr><th>c</th></tr></table>",
                "a b<br>c",
            ),
            ("<span>a</span><font>b</font>", "ab"),
        ] {
            assert_eq!(sanitize(input).html, html, "of {input}");
        }
    }

    #[test]
    fn what_a_page_hides_is_dropped_whole() {
        for tag in HIDDEN.iter().chain(CODE) {
            let rich = sanitize(&format!("<p>a <{tag}><b>x</b></{tag}>b</p>"));
            assert_eq!(rich.html, "<p>a b</p>", "{tag}");
        }
        // These show what is in them, so their words stay.
        for tag in ["textarea", "xmp", "button"] {
            let rich = sanitize(&format!("<p>a <{tag}><b>x</b></{tag}>b</p>"));
            assert_eq!(rich.html, "<p>a <b>x</b>b</p>", "{tag}");
        }
        for (input, html) in [
            (
                "a<!--x--!>b<!-->c<!--->d<!-- -- ->x-->e</ x>f<?x>g",
                "abcdefg",
            ),
            ("<template>a<template>b</template>c</template>d", "d"),
            ("a<script>b", "a"),
            ("a<script/>b</script>c", "ac"),
            ("a<title />b</title>c", "ac"),
            ("a<!--b", "a"),
        ] {
            assert_eq!(sanitize(input).html, html, "of {input}");
        }
    }

    /// Only code and a comment take the rest of a body with them.
    #[test]
    fn a_tag_that_never_ends_hides_nothing() {
        for (input, html) in [
            (
                "<svg viewBox=\"0 0 1 1\"><title/><path d=\"M0 0\"/></svg><p>Hello</p>",
                "<p>Hello</p>",
            ),
            ("<svg><style/><path/></svg>after", "after"),
            ("<svg><style/></svg>a<style>b</style>c", "ac"),
            ("add a <title> tag to the page", "add a  tag to the page"),
            ("use <iframe> or <template> here", "use  or  here"),
            (
                "<p>one <iframe src=\"x\"> two</p><p>three</p>",
                "<p>one  two</p><p>three</p>",
            ),
            ("<title>a</title>b<title>c", "bc"),
            ("<template><title>a</title>b<template>c", "bc"),
            ("<title src=x/>a</title>b", "b"),
        ] {
            assert_eq!(sanitize(input).html, html, "of {input}");
        }
    }

    /// Markup browsers repair keeps its words, lines and most of its marks.
    /// The text is what stands between `<` and `>`, so neither may come out
    /// of an attribute as itself.
    #[test]
    fn attributes_are_no_words() {
        let body = sanitize(r#"<p><a href="https://a.test/?q=a>b" title="x > y < z">w</a></p>"#);
        assert_eq!(body.text, "w");
        assert!(
            body.html.contains("title=\"x &gt; y &lt; z\""),
            "{}",
            body.html
        );
    }

    #[test]
    fn misplaced_tags_are_repaired() {
        for (input, html) in [
            ("<p><b>a<p>b</b>c", "<p><b>a</b></p><p><b>b</b>c</p>"),
            ("<b><i>a</b>b</i>c", "<b><i>a</i></b><i>b</i>c"),
            ("<b>a<p>b</b>c</p>d", "<b>a<p>bc</p></b>d"),
            (
                "<p>a<ul><li>b</p></ul>",
                "<p>a</p><ul><li>b<p></p></li></ul>",
            ),
            ("<ul><li>a<li>b</ul>", "<ul><li>a</li><li>b</li></ul>"),
            ("<h2>a<h3>b</h2>c", "<h2>a</h2><h3>b</h3>c"),
            (
                "<p>a<button><p>b</p></button>c</p>",
                "<p>a</p><p>b</p>c<p></p>",
            ),
            ("a</br>b", "a<br>b"),
        ] {
            assert_eq!(sanitize(input).html, html, "of {input}");
        }
        let rel = format!(r#"rel="{LINK_REL}""#);
        assert_eq!(
            sanitize("<a href=/1>a<a href=/2>b</a>").html,
            format!(r#"<a href="/1" {rel}>a</a><a href="/2" {rel}>b</a>"#),
        );
    }

    /// A link around blocks is kept, and one that runs into another or ends
    /// in a block keeps its own words and no more.
    #[test]
    fn a_link_never_takes_anothers_words() {
        for (input, html) in [
            (
                "<a href=/1><h2>a</h2><p>b</p></a>",
                "<a href=/1><h2>a</h2><p>b</p></a>",
            ),
            (
                "<a name=links><ul><li><a href=/1>one</a></li><li><a href=/2>two</a></li></ul>",
                "<ul><li><a href=/1>one</a></li><li><a href=/2>two</a></li></ul>",
            ),
            (
                "<a href=/1><p>x</a> and <a href=/2>y</a></p>",
                "<p><a href=/1>x</a> and <a href=/2>y</a></p>",
            ),
            (
                "<a name=top>Intro<p>See <a href=/2>docs</a></p>",
                "Intro<p>See <a href=/2>docs</a></p>",
            ),
            (
                "<a href=/1><b>a<hr>b<ul><li>c</a>d</b></ul>e",
                "<a href=/1><b>a</b></a><hr><a href=/1><b>b</b></a>\
                 <ul><li><a href=/1><b>c</b></a><b>d</b></li></ul>e",
            ),
        ] {
            let html = html
                .replace("=/1>", &format!("=\"/1\" rel=\"{LINK_REL}\">"))
                .replace("=/2>", &format!("=\"/2\" rel=\"{LINK_REL}\">"));
            assert_eq!(sanitize(input).html, html, "of {input}");
            assert_eq!(sanitize(&html).html, html, "of {html}");
        }
    }

    #[test]
    fn only_a_few_attributes_stay() {
        let rich = sanitize(
            "<ol start=5 lang=ru title=t type=i><li value=2>a</ol><hr width=9 size=9 align=x>\
             <blockquote cite=/x><del datetime=x cite=/x>b</del></blockquote>\
             <p start=3 href=/x>c<a hreflang=ru href=/y>d</a></p>",
        );
        assert_eq!(
            rich.html,
            format!(
                r#"<ol start="5" lang="ru" title="t"><li>a</li></ol><hr><blockquote><del>b</del></blockquote><p>c<a href="/y" rel="{LINK_REL}">d</a></p>"#
            )
        );
    }

    /// The parser writes marks left open again in every block after them,
    /// with whatever attributes they have.
    #[test]
    fn open_marks_are_not_multiplied() {
        let distinct: String = (0..1_500).map(|i| format!("<b title={i}>")).collect();
        let long = format!("<a href=\"/{}\">", "x".repeat(20_000));
        let titled = format!("<i title=\"{}\">", "x".repeat(20_000));
        for (what, body) in [
            (
                "marks",
                format!("<p>{distinct}</p>{}", "<p>x".repeat(5_000)),
            ),
            ("a link", format!("<p>{long}</p>{}", "<p>x".repeat(5_000))),
            ("a mark", format!("<p>{titled}</p>{}", "<p>x".repeat(5_000))),
            (
                "misnested",
                format!("{distinct}{}", "<u></b>x</u><i>".repeat(3_000)),
            ),
            (
                "links over blocks",
                format!("{long}<p></a>{}", "<p></a>x".repeat(3_000)),
            ),
        ] {
            let html = sanitize(&body).html;
            assert!(
                html.len() < 5 * body.len(),
                "{what}: {} bytes became {}",
                body.len(),
                html.len()
            );
        }
    }

    /// The longest body of any kind takes a moment, whatever is in it. The
    /// limit is far above what it takes, and far below the minutes it took.
    #[test]
    fn hostile_bodies_are_read_quickly() {
        let started = std::time::Instant::now();
        for part in [
            "<ul><li>",
            "<b>",
            "<blockquote>x",
            "<b></p>",
            "<p><b><i>",
            "<div>",
            "&",
            "«",
            "</p>",
            "<td>",
        ] {
            let body = part.repeat(200_000 / part.len());
            let html = sanitize(&body).html;
            let deepest = ["<ul", "<b>", "<blockquote"]
                .map(|tag| html.split("</").map(|run| run.matches(tag).count()).max());
            assert!(
                deepest.into_iter().flatten().all(|open| open <= MAX_DEPTH),
                "{part} is nested {deepest:?} deep"
            );
        }
        for body in [
            many_attributes(99_990),
            // Comments and quotes that hide where the tag starts.
            format!("<!-- <b x=\" -->{}", many_attributes(90_000)),
            format!("<title><b x='</title>{}", many_attributes(90_000)),
            "<title><iframe><template>".repeat(8_000),
            "<title/><style/>".repeat(12_000),
            format!("<a href=\"/{}\">", "x".repeat(9_000)) + &"<p>x</a><a>".repeat(17_000),
        ] {
            assert!(sanitize_within(&body, 200_000).is_some());
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
    }

    /// A tag with `count` attributes, as short as they get.
    fn many_attributes(count: u32) -> String {
        let names = (0..count).filter_map(|i| char::from_u32(0x3400 + i));
        let names: String = names.flat_map(|name| [' ', name]).collect();
        format!("<b{names}>x</b>")
    }

    /// Every tag and the text of `html`, as the parser reads them.
    #[derive(Default)]
    struct Seen(RefCell<(Vec<Tag>, String)>);

    impl TokenSink for Seen {
        type Handle = ();

        fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
            let mut seen = self.0.borrow_mut();
            match token {
                Token::TagToken(tag) => seen.0.push(tag),
                Token::CharacterTokens(text) => seen.1.push_str(&text),
                _ => {}
            }
            TokenSinkResult::Continue
        }
    }

    fn seen(html: &str) -> (Vec<Tag>, String) {
        let tokenizer = Tokenizer::new(Seen::default(), TokenizerOpts::default());
        let queue = BufferQueue::default();
        queue.push_back(StrTendril::from_slice(html));
        let _ = tokenizer.feed(&queue);
        tokenizer.end();
        tokenizer.sink.0.into_inner()
    }

    /// A tag past the limit would be read in time that grows with the square
    /// of its length, so nothing before it may hide where it starts.
    #[test]
    fn no_tag_has_more_attributes_than_are_read() {
        for before in [
            "",
            "<",
            "</",
            "<!-- <b x=\" -->",
            "<!--><b x='>",
            "<!x \">",
            "</ x='>",
            "<b x=\">\">",
            "<b x='\">",
            "<b =\">",
            "<b x=y\">",
            "<b x/=\">",
            "<b/x = \">\"/>",
            "<b \">",
            "<script><b x=\"</script>",
            "<title><b x='</title >",
            "<title/><!-- \"-->",
            "<template><p x=\"</template>",
            "<svg><style/><![CDATA[ <b x=\"]]>",
        ] {
            for tag in [
                many_attributes(300),
                many_attributes(300).replace('b', "/b"),
                many_attributes(300).replace(' ', "/"),
                format!("<b{}>", " x=\">\"".repeat(300)),
                format!("<b{}>", "x=''".repeat(300).replacen('x', " x", 1)),
            ] {
                let (tags, _) = seen(&shown(&format!("{before}{tag}")));
                let most = tags.iter().map(|tag| tag.attrs.len()).max();
                assert!(most <= Some(MAX_ATTRIBUTES), "{most:?} after {before}");
            }
        }
        let some = format!("<a{} href=/1>x</a>", " x".repeat(MAX_ATTRIBUTES - 1));
        assert!(sanitize(&some).html.contains("/1"));
    }

    #[test]
    fn a_long_text_is_kept_whole() {
        let words = "« R&amp;D » ".repeat(2_000);
        let body = format!("<p>{words}</p><pre>\n{words}</pre>");
        assert_eq!(sanitize(&body).html, CLEANER.clean(&body).to_string());
        let rich = sanitize(&format!("<p title=\"{words}\">{words}</p>"));
        assert_eq!(
            rich.html,
            format!("<p>{words}</p>"),
            "the title is no title"
        );
    }

    #[test]
    fn a_body_fits_its_column_or_is_refused() {
        let fits = |input: &str, max| sanitize_within(input, max).is_some();
        assert!(fits("<p>ab</p>", 9) && !fits("<p>ab</p>", 8));
        assert!(!fits("&&&&", 10), "it would be kept as 20 characters");
        assert!(!fits("<div>ab</div>", 8), "it was sent longer");
        assert!(fits("ДДДД", 4), "characters, not bytes");
    }

    /// Pieces of pages and of ways past a sanitizer, in any order: tags the
    /// parser moves, closes by itself or reads as text, half-written ones,
    /// and URLs that hide their scheme.
    fn html_like() -> impl Strategy<Value = String> {
        let part = prop_oneof![
            4 => prop::sample::select(TAGS).prop_map(|t| format!("<{t}>")),
            3 => prop::sample::select(TAGS).prop_map(|t| format!("</{t}>")),
            2 => prop::sample::select(vec![
                "<div>", "</div>", "<button>", "</button>", "<table>", "<td>", "</table>",
                "<template>", "<select>", "<option>", "<object>", "<marquee>", "<svg>", "</svg>",
                "<math>", "<mtext>", "<foreignObject>", "<desc>", "<img src=x onerror=y>",
                "<script>", "</script>", "<style>", "</style>", "<textarea>", "</textarea>",
                "<title>", "</title>", "<iframe>", "</iframe>", "<noscript>", "<xmp>",
                "<plaintext>", "<form action=//x>", "<base href=//x>", "<body onload=x>",
            ]).prop_map(String::from),
            2 => (
                prop::sample::select(vec![
                    "a", "A", "p", "ol", "del", "hr", "blockquote", "svg", "use",
                ]),
                prop::sample::select(vec![
                    "href", "HREF", "title", "lang", "rel", "target", "onclick", "style", "class",
                    "xlink:href", "hreflang", "cite", "datetime", "start", "width",
                ]),
                prop::sample::select(vec!["\"", "'", ""]),
                prop::sample::select(vec![
                    "https://una.io/?a=1&b", "HTTP://x", "mailto:a@b.c", "/p/1", "//h/x", "#top",
                    "javascript:x", "JaVa\tScRiPt:x", " \u{1}javascript:x", "java&#10;script:x",
                    "javascript&colon;x", "data:text/html,<b>", "vbscript:x", "ftp://x", "tel:1",
                    "</p><script>", "\0", "я:x", "",
                ]),
                prop::sample::select(vec!["\"", "'", ""]),
                prop::sample::select(vec![">", "/>", " x>", ""]),
            ).prop_map(|(tag, name, open, value, close, end)| {
                format!("<{tag} {name}={open}{value}{close}{end}")
            }),
            2 => prop::sample::select(vec![
                "<!--", "-->", "--!>", "<![CDATA[", "]]>", "<?x", "<!DOCTYPE html>", "<", "</", ">",
                "&", "&lt;", "&gt;", "&amp;", "&amp;lt;", "&lt;script&gt;", "&#0;", "&#13;",
                "&nbsp;", "&#x3c;b>", "&quot;", "\"", "'", "\0", "\r\n", "\n", "\t", " ",
            ]).prop_map(String::from),
            2 => prop::sample::select(vec!["a", "word", "Дружба", "字", "👋🏽", "\u{a0}", "\u{2028}"])
                .prop_map(String::from),
            1 => any::<char>().prop_map(String::from),
        ];
        prop::collection::vec(part, 0..24).prop_map(|parts| parts.concat())
    }

    /// Words among tags that are only markup: nothing here is read as text
    /// that isn't a word, and nothing moves or drops a word.
    fn words_in_tags() -> impl Strategy<Value = (String, String)> {
        let tag = prop_oneof![
            prop::sample::select(TAGS),
            prop::sample::select(vec!["div", "span", "button", "font", "section", "object"]),
        ];
        let part = prop_oneof![
            (tag, prop::sample::select(vec!["<", "</"]))
                .prop_map(|(tag, open)| { (format!("{open}{tag} class=\"x>y\">"), "") }),
            prop::sample::select(vec!["a", "word", "Дружба", "字", "👋🏽"])
                .prop_map(|word| (word.to_owned(), word)),
            prop::sample::select(vec![" ", "\n", "\r\n", "\t"])
                .prop_map(|space| (space.to_owned(), "")),
        ];
        prop::collection::vec(part, 0..24).prop_map(|parts| parts.into_iter().unzip())
    }

    /// Bodies as an editor writes them: marks in lines, lines in blocks,
    /// lists in items, blocks in quotes. Ends HTML lets out may be left out.
    fn written_body() -> impl Strategy<Value = String> {
        let words = prop::sample::select(vec![
            "a",
            "two words",
            "Дружба",
            "👋🏽",
            "&lt;b&gt;",
            "R&amp;D",
            "&amp;lt;",
            "\"",
            "x&nbsp;y",
            "<br>",
            " ",
        ])
        .prop_map(String::from);
        let marks = prop::sample::select(vec![
            "strong",
            "b",
            "em",
            "i",
            "u",
            "s",
            "del",
            "code",
            "i lang=\"en\"",
        ]);
        let inline = words.prop_recursive(3, 12, 3, move |inner| {
            (marks.clone(), prop::collection::vec(inner, 0..3)).prop_map(|(tag, parts)| {
                let name = tag.split(' ').next().unwrap_or_default();
                format!("<{tag}>{}</{name}>", parts.concat())
            })
        });
        let link = (
            inline.clone(),
            prop::sample::select(vec!["https://una.io/?a=1&amp;b", "/p/1", "javascript:x"]),
        )
            .prop_map(|(words, href)| {
                format!("<a href=\"{href}\" title=\"&quot;&lt;\">{words}</a>")
            });
        let line = prop::collection::vec(prop_oneof![3 => inline, 1 => link], 0..4)
            .prop_map(|parts| parts.concat());
        let block = prop_oneof![
            4 => (
                prop::sample::select(vec!["p", "h2", "h3", "h4", "pre", "blockquote"]),
                line.clone(),
            )
                .prop_map(|(tag, line)| format!("<{tag}>{line}</{tag}>")),
            1 => line.clone().prop_map(|line| format!("<p lang=\"ru\">{line}")),
            1 => Just("<hr>".to_owned()),
            1 => Just("\n".to_owned()),
        ];
        let block = block.prop_recursive(4, 24, 3, move |inner| {
            let blocks = prop::collection::vec(inner, 0..3).prop_map(|blocks| blocks.concat());
            let item = (
                line.clone(),
                blocks.clone(),
                prop::sample::select(vec!["</li>", ""]),
            )
                .prop_map(|(line, blocks, end)| format!("<li>{line}{blocks}{end}"));
            let items = prop::collection::vec(item, 0..3).prop_map(|items| items.concat());
            prop_oneof![
                (prop::sample::select(vec!["blockquote", "b"]), blocks)
                    .prop_map(|(tag, blocks)| (tag, tag, blocks)),
                (
                    prop::sample::select(vec![("ul", "ul"), ("ol start=\"3\"", "ol")]),
                    items
                )
                    .prop_map(|((tag, name), items)| (tag, name, items)),
            ]
            // A paragraph left open ends before the next block, not a mark.
            .prop_map(|(tag, name, within)| match name {
                "b" => format!("<hr><b>{within}<hr></b>"),
                _ => format!("<{tag}>{within}</{name}>"),
            })
        });
        prop::collection::vec(block, 0..6).prop_map(|blocks| blocks.concat())
    }

    /// Text that reads like markup and entities.
    fn typed_text() -> impl Strategy<Value = String> {
        let part = prop_oneof![
            3 => prop::sample::select(vec![
                "&", "&amp;", "&lt;", "&gt;", "&quot;", "&#39;", "&nbsp;", "amp;", "lt;", "<br>",
                "</p>", "<b", ">", "\"", "'", ";", " ", "\n", "\t", "\r\n", "Дружба", "👋🏽",
            ]).prop_map(String::from),
            1 => any::<char>()
                .prop_filter("no body can hold a NUL", |c| *c != '\0')
                .prop_map(String::from),
        ];
        prop::collection::vec(part, 0..12).prop_map(|parts| parts.concat())
    }

    /// The list as a reviewer agreed to it: a tag added to `TAGS` is added
    /// here too, on purpose.
    #[rustfmt::skip]
    const ALLOWED: [&str; 20] = [
        "p", "br", "strong", "b", "em", "i", "u", "s", "del", "a", "ul", "ol", "li", "blockquote",
        "code", "pre", "h2", "h3", "h4", "hr",
    ];

    /// What is not allowed in `html`, read the strict way a sanitizer should
    /// write it: every `<` opens an allowed tag, and every attribute is
    /// double-quoted and holds no angle bracket.
    fn refused(html: &str) -> Option<String> {
        let mut pieces = html.split('<');
        if pieces.next().is_some_and(|text| text.contains('>')) {
            return Some("a stray >".to_owned());
        }
        for piece in pieces {
            let Some((tag, text)) = piece.split_once('>') else {
                return Some(format!("an open tag: {piece}"));
            };
            if text.contains('>') {
                return Some(format!("a stray > in {text}"));
            }
            if tag.strip_prefix('/').is_some_and(|t| ALLOWED.contains(&t)) {
                continue;
            }
            let (name, mut rest) = tag.split_at(tag.find(' ').unwrap_or(tag.len()));
            if !ALLOWED.contains(&name) {
                return Some(format!("the tag {tag}"));
            }
            if name == "a" && !tag.ends_with(" rel=\"noopener noreferrer nofollow ugc\"") {
                return Some(format!("a link without its rel: {tag}"));
            }
            while !rest.is_empty() {
                let attribute = rest
                    .strip_prefix(' ')
                    .and_then(|r| r.split_once("=\""))
                    .and_then(|(key, r)| r.split_once('"').map(|(value, r)| (key, value, r)));
                let Some((key, value, after)) = attribute else {
                    return Some(format!("the attributes {rest}"));
                };
                let allowed = match (name, key) {
                    (_, "title" | "lang") | ("ol", "start") | ("a", "rel") => true,
                    ("a", "href") => harmless(value),
                    _ => false,
                };
                if !allowed {
                    return Some(format!("{key}={value} on {name}"));
                }
                rest = after;
            }
        }
        None
    }

    /// Whether a browser, which drops control characters from a URL, would
    /// find no scheme in `url` but the allowed ones.
    fn harmless(url: &str) -> bool {
        let seen: String = url
            .chars()
            .filter(|c| !c.is_ascii_control() && *c != ' ')
            .collect();
        let part_of_a_scheme = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
        match seen.split_once(':') {
            Some((scheme, _))
                if scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                    && scheme.chars().all(part_of_a_scheme) =>
            {
                ["http", "https", "mailto"].contains(&scheme.to_ascii_lowercase().as_str())
            }
            _ => true,
        }
    }

    fn without_spaces(text: &str) -> String {
        text.split_whitespace().collect()
    }

    proptest! {
        #[test]
        fn only_what_is_allowed_survives(input in html_like()) {
            let rich = sanitize(&input);
            prop_assert_eq!(refused(&rich.html), None, "in {}", rich.html);
            // The database can't hold the character.
            prop_assert!(!rich.html.contains('\0') && !rich.text.contains('\0'));
            for line in rich.text.split('\n').filter(|_| !rich.text.is_empty()) {
                prop_assert!(!line.is_empty());
                prop_assert_eq!(line, line.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        }

        /// Every word is found by search, in order, and no tag is read as one.
        #[test]
        fn the_text_is_the_words((input, words) in words_in_tags()) {
            prop_assert_eq!(without_spaces(&sanitize(&input).text), words);
        }

        /// A line ends where the next block starts, also inside another:
        /// words of two blocks are never one word.
        #[test]
        fn blocks_in_blocks_are_lines_too(
            parts in prop::collection::vec(
                (
                    prop::sample::select(vec![
                        "<br>", "<hr>", "<p>", "<blockquote>", "<ul><li>", "<ol><li>", "<h2>",
                        "<h3>", "<pre>", "<div>", "</div>", "<tr>", "<h1>", "</h6>",
                    ]),
                    prop::sample::select(vec!["a", "two words", "Дружба"]),
                ),
                0..7,
            ),
        ) {
            let mut html = "<blockquote>x".to_owned();
            let mut lines = vec!["x"];
            for (tag, line) in parts {
                html += tag;
                html += line;
                lines.push(line);
            }
            prop_assert_eq!(sanitize(&html).text, lines.join("\n"), "of {}", html);
        }

        /// Side by side, whatever separates them, blocks are a line each.
        #[test]
        fn each_block_is_a_line(
            blocks in prop::collection::vec(
                (
                    prop::sample::select(vec!["p", "li", "h2", "h3", "h4", "blockquote", "pre"]),
                    "[a-zД字]{1,5}( [a-z]{1,4}){0,2}",
                    prop::sample::select(vec!["", "\n", "<hr>", "<br>", "<p></p>"]),
                ),
                0..6,
            ),
        ) {
            let html: String = blocks
                .iter()
                .map(|(tag, line, between)| format!("<{tag}>{line}</{tag}>{between}"))
                .collect();
            let lines: Vec<_> = blocks.into_iter().map(|(_, line, _)| line).collect();
            prop_assert_eq!(sanitize(&html).text, lines.join("\n"));
        }

        /// A stored body is sanitized again when it is edited, and a summary
        /// is taken for the author's own when its text comes out different.
        #[test]
        fn a_sanitized_body_stays_as_it_is(input in written_body()) {
            let once = sanitize(&input);
            prop_assert_eq!(sanitize(&once.html), once);
        }

        /// The parser would find the same tags and text in the input.
        #[test]
        fn what_is_shown_is_all_there_is(
            parts in prop::collection::vec(
                prop_oneof![
                    html_like(),
                    prop::sample::select(vec![
                        "<b", "</i", "<a x", "=", "\"", "'", "/", "/>", ">", " ", "<", "<!--", "--",
                        "!>", "-", "x", "\r", "\x0c", "&am", "p;", "</", "<!", "<?", "字", "\u{a0}",
                    ]).prop_map(String::from),
                ],
                0..12,
            ),
        ) {
            let mut input = parts.concat();
            for name in HIDDEN.iter().chain(CODE) {
                input = input.replace(name, "x");
            }
            prop_assert_eq!(seen(&shown(&input)), seen(&input), "of {}", input);
        }

        /// Each word leads where the link it was written in does.
        #[test]
        fn words_keep_their_links(
            parts in prop::collection::vec(
                prop::sample::select(vec![
                    "<a>", "<a>", "</a>", "</a>", "w", "w", "w", "<p>", "</p>", "<ul>", "<li>",
                    "</ul>", "<b>", "</b>", "<hr>", "<h2>", "</h2>", "<blockquote>", "<div>",
                ]),
                0..16,
            ),
        ) {
            let (mut html, mut expected, mut link) = (String::new(), Vec::new(), None);
            for (i, part) in parts.into_iter().enumerate() {
                match part {
                    "<a>" => {
                        link = Some(format!("/{i}"));
                        html += &format!("<a href=/{i}>");
                    }
                    "w" => {
                        expected.push((format!("w{i}"), link.clone()));
                        html += &format!("w{i} ");
                    }
                    _ => {
                        if part == "</a>" {
                            link = None;
                        }
                        html += part;
                    }
                }
            }
            let clean = sanitize(&html).html;
            let (mut found, mut link) = (Vec::new(), None);
            for piece in clean.split('<') {
                let (tag, words) = piece.split_once('>').unwrap_or(("", piece));
                if let Some(attributes) = tag.strip_prefix("a ") {
                    prop_assert_eq!(&link, &None, "a link in a link in {}", clean);
                    link = attributes.split('"').nth(1).map(String::from);
                } else if tag == "/a" {
                    link = None;
                }
                found.extend(words.split_whitespace().map(|w| (w.to_owned(), link.clone())));
            }
            prop_assert_eq!(found, expected, "{} from {}", clean, html);
        }

        /// What needs no repair is cleaned as the parser reads it.
        #[test]
        fn a_written_body_is_only_cleaned(input in written_body()) {
            prop_assert_eq!(sanitize(&input).html, CLEANER.clean(&input).to_string());
        }

        /// The repaired tags are where they stay, so the text is the same.
        #[test]
        fn any_text_stays_when_sanitized_again(input in html_like()) {
            let once = sanitize(&input);
            prop_assert_eq!(sanitize(&once.html).text, once.text);
        }

        /// Tags write no more than a few times what was sent, in any order.
        #[test]
        fn the_html_is_about_as_long_as_the_input(
            input in html_like(),
            marks in 0usize..60,
            blocks in 0usize..60,
        ) {
            let open: String = (0..marks).map(|i| format!("<b title={i}>")).collect();
            let input = format!("{input}<p>{open}</p>{}", "<p>x".repeat(blocks));
            let html = sanitize(&input).html;
            prop_assert!(html.len() <= 2_000 + 20 * input.len(), "{} bytes", html.len());
        }

        /// Text with markup in it, sent escaped, is shown as it was typed.
        #[test]
        fn escaped_text_comes_back(typed in typed_text()) {
            let escaped = typed.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            let words: Vec<_> = typed.split_whitespace().collect();
            prop_assert_eq!(sanitize(&format!("<p>{escaped}</p>")).text, words.join(" "));
        }

        /// As many whole words as fit, and the ellipsis on top of `max`.
        #[test]
        fn an_excerpt_is_the_start_of_the_text(
            text in "[a-z字]{1,9}([ \n][a-z字]{1,9}){0,12}",
            max in 10usize..60,
        ) {
            let rich = RichText { html: String::new(), text };
            let excerpt = rich.excerpt(max);
            if rich.text.chars().count() <= max {
                prop_assert_eq!(excerpt, rich.text);
            } else {
                let start = excerpt.strip_suffix('…').unwrap_or_default();
                let length = start.chars().count();
                prop_assert!(excerpt.ends_with('…') && length <= max);
                let rest = rich.text.strip_prefix(start).unwrap_or_default();
                prop_assert!(rest.starts_with(char::is_whitespace), "a word is cut: {}", excerpt);
                let next = rest.split_whitespace().next().unwrap_or_default();
                prop_assert!(length + 1 + next.chars().count() >= max, "cut early: {}", excerpt);
            }
        }
    }
}

//! The message format, read in one place: what checks a message before it
//! is stored, what lists its arguments and what renders it all go through
//! [`Pieces`], so they can't disagree about what a message says.
//!
//! A message is text with arguments, `{name}`, and plurals:
//!
//! ```text
//! {name, plural, <selector> {text} <selector> {text} ...}
//! ```
//!
//! - `{{` is a literal `{`, the only escape outside a plural. A `}` alone
//!   is itself, and so is `#`.
//! - Whitespace (spaces, tabs, line breaks) is free around the name, the
//!   commas, the keyword `plural`, the selectors and between branches.
//! - A selector is `=N` (1 to 9 digits, compared as a number) or one of
//!   `zero one two few many other`. `other` is required, none comes twice,
//!   and there are at most [`MAX_BRANCHES`].
//! - A branch's text holds arguments and `{{` as elsewhere; `#` is the
//!   number as its value was given and `##` a literal `#`. It can't hold a
//!   `}` or another plural.
//! - A message isn't stored with a `}` after a plural that no `{{` since
//!   the plural pairs with: it is one meant for a branch's text, which
//!   ended at the `}` before it.
//!
//! The number is the argument's value when that is 1 to 18 ASCII digits.
//! The branch is `=N` for that number, else the one named by the number's
//! plural category in the language the message is written in, else
//! `other`; a value that isn't such a number takes `other`. An argument
//! without a value leaves its `{name}`, or its whole plural, as written.
//!
//! Anything that isn't a well-formed plural reads as it did before there
//! were plurals: `{`, whatever is up to the next `}`, as an argument's
//! name. Rendering never fails; only [`arguments`] refuses.
//!
//! NEO and Studio read the same format with `message.ts` of
//! `una-rs-client`; a change here is a change there. Both pass the cases
//! of `neo/packages/una-rs-client/test/message-cases.json`.

use super::MAX_ARGUMENT_LEN;
use super::plural::{Category, Rules};

/// The most branches one plural may have: the six categories and a few
/// exact numbers.
pub(super) const MAX_BRANCHES: usize = 12;
/// The longest run of digits `=N` may have.
const MAX_EXACT_DIGITS: usize = 9;
/// The longest run of digits a value may be to count as a number.
const MAX_NUMBER_DIGITS: usize = 18;

pub(super) fn is_argument_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= MAX_ARGUMENT_LEN
        && bytes
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
        && bytes.all(is_name_byte)
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

fn skip_spaces(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).copied().is_some_and(is_space) {
        at += 1;
    }
    at
}

/// Which branch of a plural: an exact number or a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Selector {
    Exactly(u32),
    Category(Category),
}

/// The selector `token` spells, and whether it is `=N` written with
/// leading zeros.
fn selector(token: &str) -> Option<(Selector, bool)> {
    match token.strip_prefix('=') {
        Some(digits) => {
            let valid = (1..=MAX_EXACT_DIGITS).contains(&digits.len())
                && digits.bytes().all(|b| b.is_ascii_digit());
            let number = valid.then(|| digits.parse().ok()).flatten()?;
            let padded = digits.len() > 1 && digits.starts_with('0');
            Some((Selector::Exactly(number), padded))
        }
        None => Category::from_name(token).map(|c| (Selector::Category(c), false)),
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Branch<'a> {
    pub selector: Selector,
    /// What the branch says, between its braces.
    pub text: &'a str,
}

/// A well-formed plural.
#[derive(Debug, Clone, Copy)]
pub(super) struct Plural<'a> {
    /// The argument whose value chooses the branch.
    pub name: &'a str,
    /// All of it as written, from `{` to `}`.
    pub raw: &'a str,
    branches: [Branch<'a>; MAX_BRANCHES],
    len: usize,
    /// The first `=N` written with leading zeros: read, but not stored.
    padded: Option<&'a str>,
}

impl<'a> Plural<'a> {
    pub fn branches(&self) -> &[Branch<'a>] {
        &self.branches[..self.len]
    }

    /// The text for `value`: the branch `=N` when the value is that
    /// number, else its category's by `rules` (without rules, none), else
    /// `other`.
    fn choose(&self, value: &str, rules: Option<&Rules>) -> &'a str {
        let branches = self.branches();
        let find = |wanted: Selector| branches.iter().find(|b| b.selector == wanted);
        let chosen = number(value).and_then(|n| {
            u32::try_from(n)
                .ok()
                .and_then(|exact| find(Selector::Exactly(exact)))
                .or_else(|| rules.and_then(|r| find(Selector::Category(r.category(n)))))
        });
        chosen
            .or_else(|| find(Selector::Category(Category::Other)))
            .map_or("", |b| b.text)
    }
}

/// `value` as the number a plural chooses by: 1 to 18 ASCII digits.
fn number(value: &str) -> Option<u64> {
    ((1..=MAX_NUMBER_DIGITS).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit()))
        .then(|| value.parse().ok())
        .flatten()
}

/// What is wrong with something that starts as a plural does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PluralFlaw<'a> {
    /// After the name and its comma comes something other than
    /// `plural` and a comma.
    Keyword,
    /// Where a selector is expected stands this, which isn't one.
    Selector(&'a str),
    /// This selector isn't followed by its text in braces.
    Branch(&'a str),
    /// This selector is there twice.
    Twice(&'a str),
    /// There is no `other`.
    MissingOther,
    /// More than [`MAX_BRANCHES`] branches.
    TooMany,
    /// A branch holds another plural.
    Nested,
    /// A branch has a `{` that neither is doubled nor opens `{name}`.
    Placeholder,
    /// The text ends inside the plural.
    Unclosed,
    /// After a branch comes neither a selector nor the closing brace: the
    /// branch had a `}` in its text.
    Stray,
    /// `=N` with leading zeros.
    Padded(&'a str),
    /// After the plural stands a `}` that no `{{` since it pairs with: a
    /// branch's text had a `}` that closed it early, and the text still
    /// read as a plural.
    Trailing,
}

impl PluralFlaw<'_> {
    /// One sentence saying what to change.
    pub fn sentence(&self) -> String {
        const SELECTORS: &str =
            "`zero`, `one`, `two`, `few`, `many`, `other` or `=` and a number of up to 9 digits";
        match self {
            Self::Keyword => {
                "Write a plural as `{name, plural, one {…} other {…}}`: `plural` and a comma come after the argument's name.".to_owned()
            }
            Self::Selector("") => {
                format!("Name each form of a plural before its text: {SELECTORS}.")
            }
            Self::Selector(token) => {
                format!("`{token}` isn't a form of a plural: write {SELECTORS}.")
            }
            Self::Branch(token) => {
                format!("Write the text of `{token}` in braces after it: `{token} {{…}}`.")
            }
            Self::Twice(token) => format!("The plural has `{token}` twice."),
            Self::MissingOther => {
                "A plural needs the form `other`, for every number its other forms don't take.".to_owned()
            }
            Self::TooMany => format!("A plural has at most {MAX_BRANCHES} forms."),
            Self::Nested => "A form's text can't hold another plural.".to_owned(),
            Self::Placeholder => {
                "In a form's text, write an argument as `{name}` and a literal brace as `{{`.".to_owned()
            }
            Self::Unclosed => {
                "The plural isn't closed: each form's text ends with `}`, and so does the plural.".to_owned()
            }
            Self::Stray => {
                "After a form's text comes another form or the plural's closing `}`: a form's text can't hold a `}`.".to_owned()
            }
            Self::Trailing => {
                "There is a `}` on its own after the plural: a form's text can't hold a `}`, and ends at the first one.".to_owned()
            }
            Self::Padded(token) => {
                let digits = token.trim_start_matches('=').trim_start_matches('0');
                let digits = if digits.is_empty() { "0" } else { digits };
                format!("Write `={digits}`, not `{token}`.")
            }
        }
    }
}

/// Whether `text`, which starts with `{`, starts as a plural does: the
/// brace, a name and a comma. Answers where the comma is.
fn plural_head(text: &str) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    let start = skip_spaces(bytes, 1);
    let mut at = start;
    while bytes.get(at).copied().is_some_and(is_name_byte) {
        at += 1;
    }
    let name = &text[start..at];
    let comma = skip_spaces(bytes, at);
    (is_argument_name(name) && bytes.get(comma) == Some(&b',')).then_some((name, comma))
}

/// The plural `text` starts with, `text` starting with `{`: `None` when it
/// doesn't start as one, and what is wrong with it when it isn't one.
fn plural(text: &str) -> Option<Result<Plural<'_>, PluralFlaw<'_>>> {
    let (name, comma) = plural_head(text)?;
    Some(plural_body(text, name, comma + 1))
}

fn plural_body<'a>(
    text: &'a str,
    name: &'a str,
    mut at: usize,
) -> Result<Plural<'a>, PluralFlaw<'a>> {
    let bytes = text.as_bytes();
    at = skip_spaces(bytes, at);
    let Some(after) = text[at..].strip_prefix("plural") else {
        return Err(PluralFlaw::Keyword);
    };
    at = skip_spaces(bytes, text.len() - after.len());
    if bytes.get(at) != Some(&b',') {
        return Err(PluralFlaw::Keyword);
    }
    at += 1;
    let mut plural = Plural {
        name,
        raw: "",
        branches: [Branch {
            selector: Selector::Category(Category::Other),
            text: "",
        }; MAX_BRANCHES],
        len: 0,
        padded: None,
    };
    loop {
        at = skip_spaces(bytes, at);
        match bytes.get(at) {
            None => return Err(PluralFlaw::Unclosed),
            Some(b'}') => break,
            Some(_) => {}
        }
        // What stands where a selector should: up to a space or a brace.
        let start = at;
        while bytes
            .get(at)
            .is_some_and(|b| !is_space(*b) && !matches!(b, b'{' | b'}'))
        {
            at += 1;
        }
        let token = &text[start..at];
        at = skip_spaces(bytes, at);
        let opens = bytes.get(at) == Some(&b'{');
        let Some((selector, padded)) = selector(token) else {
            return Err(if plural.len > 0 && !opens {
                PluralFlaw::Stray
            } else {
                PluralFlaw::Selector(token)
            });
        };
        if !opens {
            return Err(PluralFlaw::Branch(token));
        }
        if plural.branches().iter().any(|b| b.selector == selector) {
            return Err(PluralFlaw::Twice(token));
        }
        if plural.len == MAX_BRANCHES {
            return Err(PluralFlaw::TooMany);
        }
        let close = branch_end(text, at + 1)?;
        plural.branches[plural.len] = Branch {
            selector,
            text: &text[at + 1..close],
        };
        plural.len += 1;
        if padded && plural.padded.is_none() {
            plural.padded = Some(token);
        }
        at = close + 1;
    }
    if !plural
        .branches()
        .iter()
        .any(|b| b.selector == Selector::Category(Category::Other))
    {
        return Err(PluralFlaw::MissingOther);
    }
    plural.raw = &text[..=at];
    Ok(plural)
}

/// Where the branch whose text starts at `from` ends: at its `}`.
fn branch_end(text: &str, from: usize) -> Result<usize, PluralFlaw<'_>> {
    let bytes = text.as_bytes();
    let mut at = from;
    loop {
        match bytes.get(at) {
            None => return Err(PluralFlaw::Unclosed),
            Some(b'}') => return Ok(at),
            Some(b'{') if bytes.get(at + 1) == Some(&b'{') => at += 2,
            Some(b'{') => {
                let mut end = at + 1;
                while bytes.get(end).copied().is_some_and(is_name_byte) {
                    end += 1;
                }
                if bytes.get(end) == Some(&b'}') && is_argument_name(&text[at + 1..end]) {
                    at = end + 1;
                } else if plural_head(&text[at..]).is_some() {
                    return Err(PluralFlaw::Nested);
                } else {
                    return Err(PluralFlaw::Placeholder);
                }
            }
            Some(_) => at += 1,
        }
    }
}

/// One piece of a message.
#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::large_enum_variant,
    reason = "a piece lives on the stack while it is read; boxing a plural would allocate on every render"
)]
pub(super) enum Piece<'a> {
    Text(&'a str),
    /// `{{`: a literal `{`.
    Brace,
    /// `{…}`: `name` is what the braces hold, whatever it is, and `flaw`
    /// what is wrong with it as the plural it starts as.
    Argument {
        name: &'a str,
        raw: &'a str,
        flaw: Option<PluralFlaw<'a>>,
    },
    Plural(Plural<'a>),
    /// A `{` nothing closes, with the rest of the message.
    Open {
        raw: &'a str,
        flaw: Option<PluralFlaw<'a>>,
    },
}

/// A message's pieces in order. Every byte of the message is in exactly
/// one piece, so reading always ends.
pub(super) struct Pieces<'a> {
    rest: &'a str,
}

pub(super) fn pieces(message: &str) -> Pieces<'_> {
    Pieces { rest: message }
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        let rest = self.rest;
        if rest.is_empty() {
            return None;
        }
        let (piece, used) = match rest.find('{') {
            None => (Piece::Text(rest), rest.len()),
            Some(0) if rest[1..].starts_with('{') => (Piece::Brace, 2),
            Some(0) => match plural(rest) {
                Some(Ok(plural)) => (Piece::Plural(plural), plural.raw.len()),
                attempt => {
                    let flaw = attempt.and_then(Result::err);
                    match rest[1..].find('}') {
                        Some(close) => (
                            Piece::Argument {
                                name: &rest[1..=close],
                                raw: &rest[..close + 2],
                                flaw,
                            },
                            close + 2,
                        ),
                        None => (Piece::Open { raw: rest, flaw }, rest.len()),
                    }
                }
            },
            Some(open) => (Piece::Text(&rest[..open]), open),
        };
        self.rest = &rest[used..];
        Some(piece)
    }
}

/// One piece of a branch's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BranchPiece<'a> {
    Text(&'a str),
    /// `{{`: a literal `{`.
    Brace,
    /// `##`: a literal `#`.
    Hash,
    /// `#`: the number.
    Number,
    /// `{name}`.
    Argument(&'a str),
}

/// The pieces of a branch's text, which [`plural`] has read already.
pub(super) struct BranchPieces<'a> {
    rest: &'a str,
}

pub(super) fn branch_pieces(text: &str) -> BranchPieces<'_> {
    BranchPieces { rest: text }
}

impl<'a> Iterator for BranchPieces<'a> {
    type Item = BranchPiece<'a>;

    fn next(&mut self) -> Option<BranchPiece<'a>> {
        let rest = self.rest;
        if rest.is_empty() {
            return None;
        }
        let (piece, used) = match rest.find(['{', '#']) {
            None => (BranchPiece::Text(rest), rest.len()),
            Some(0) if rest.starts_with("{{") => (BranchPiece::Brace, 2),
            Some(0) if rest.starts_with("##") => (BranchPiece::Hash, 2),
            Some(0) if rest.starts_with('#') => (BranchPiece::Number, 1),
            Some(0) => match rest.find('}') {
                Some(close) => (BranchPiece::Argument(&rest[1..close]), close + 1),
                // Not in a branch `plural` read; the text as it is.
                None => (BranchPiece::Text(rest), rest.len()),
            },
            Some(at) => (BranchPiece::Text(&rest[..at]), at),
        };
        self.rest = &rest[used..];
        Some(piece)
    }
}

/// Why a message can't be stored as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flaw<'a> {
    /// A `{` that neither is doubled nor opens `{name}` or a plural.
    Placeholder,
    Plural(PluralFlaw<'a>),
}

/// The arguments `message` names, read strictly: its `{name}`s, and of
/// each plural the argument it chooses by and those in its branches.
pub(super) fn arguments(message: &str) -> Result<Vec<&str>, Flaw<'_>> {
    let mut names = Vec::new();
    // Since the last plural, how many `{{` no `}` has followed yet.
    let mut unpaired: Option<usize> = None;
    for piece in pieces(message) {
        match piece {
            // `{n, plural, other {a {{b}} c}}` reads as a plural whose
            // branch is `a {{b`, and ` c}}` after it: more `}` than the
            // `{{` they could go with.
            Piece::Text(text) => {
                if let Some(open) = &mut unpaired {
                    let closes = text.bytes().filter(|b| *b == b'}').count();
                    if closes > *open {
                        return Err(Flaw::Plural(PluralFlaw::Trailing));
                    }
                    *open -= closes;
                }
            }
            Piece::Brace => {
                if let Some(open) = &mut unpaired {
                    *open += 1;
                }
            }
            Piece::Argument { name, .. } if is_argument_name(name) => names.push(name),
            Piece::Argument { flaw, .. } | Piece::Open { flaw, .. } => {
                return Err(flaw.map_or(Flaw::Placeholder, Flaw::Plural));
            }
            Piece::Plural(plural) => {
                if let Some(token) = plural.padded {
                    return Err(Flaw::Plural(PluralFlaw::Padded(token)));
                }
                plural_arguments(&plural, &mut names);
                unpaired = Some(0);
            }
        }
    }
    Ok(names)
}

fn plural_arguments<'a>(plural: &Plural<'a>, names: &mut Vec<&'a str>) {
    names.push(plural.name);
    for branch in plural.branches() {
        names.extend(branch_pieces(branch.text).filter_map(|p| match p {
            BranchPiece::Argument(name) => Some(name),
            _ => None,
        }));
    }
}

/// The arguments `message` names, read the way [`render`] reads it:
/// whatever its braces hold.
pub(super) fn argument_names(message: &str) -> Vec<&str> {
    let mut names = Vec::new();
    for piece in pieces(message) {
        match piece {
            Piece::Argument { name, .. } => names.push(name),
            Piece::Plural(plural) => plural_arguments(&plural, &mut names),
            Piece::Text(_) | Piece::Brace | Piece::Open { .. } => {}
        }
    }
    names
}

/// The plurals of `message`, for checking each against a language.
pub(super) fn plurals(message: &str) -> impl Iterator<Item = Plural<'_>> {
    // Nothing without the keyword is one; most messages are told so here.
    let message = if message.contains("plural") {
        message
    } else {
        ""
    };
    pieces(message).filter_map(|p| match p {
        Piece::Plural(plural) => Some(plural),
        _ => None,
    })
}

/// Whether `message` has a plural.
pub(super) fn has_plural(message: &str) -> bool {
    plurals(message).next().is_some()
}

/// `message` with its arguments filled in from `args`, its plurals chosen
/// by `rules`: without them a plural takes `=N` or `other`.
pub(super) fn render(message: &str, args: &[(&str, &str)], rules: Option<&Rules>) -> String {
    let value = |name: &str| args.iter().find(|(k, _)| *k == name).map(|(_, v)| *v);
    let mut out = String::with_capacity(message.len());
    for piece in pieces(message) {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Brace => out.push('{'),
            Piece::Argument { name, raw, .. } => out.push_str(value(name).unwrap_or(raw)),
            Piece::Open { raw, .. } => out.push_str(raw),
            Piece::Plural(plural) => {
                let Some(chosen_by) = value(plural.name) else {
                    out.push_str(plural.raw);
                    continue;
                };
                for part in branch_pieces(plural.choose(chosen_by, rules)) {
                    match part {
                        BranchPiece::Text(text) => out.push_str(text),
                        BranchPiece::Brace => out.push('{'),
                        BranchPiece::Hash => out.push('#'),
                        BranchPiece::Number => out.push_str(chosen_by),
                        BranchPiece::Argument(name) => match value(name) {
                            Some(value) => out.push_str(value),
                            None => {
                                out.push('{');
                                out.push_str(name);
                                out.push('}');
                            }
                        },
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::Value;

    use super::*;

    /// The cases `message.ts` of `una-rs-client` passes too: the same
    /// messages and values give the same text and the same refusals there.
    const CASES: &str =
        include_str!("../../../../neo/packages/una-rs-client/test/message-cases.json");

    fn cases(list: &str) -> Vec<Value> {
        let all: Value = serde_json::from_str(CASES).unwrap();
        let cases = all[list].as_array().unwrap().clone();
        assert!(cases.len() > 10, "{list}");
        cases
    }

    #[test]
    fn messages_render_as_the_shared_cases_say() {
        for case in cases("render") {
            let message = case["message"].as_str().unwrap();
            let args: Vec<(&str, &str)> = case["args"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str().unwrap()))
                .collect();
            let rules = case["language"].as_str().map(Rules::of);
            assert_eq!(
                render(message, &args, rules.as_ref()),
                case["text"].as_str().unwrap(),
                "{case}"
            );
        }
    }

    #[test]
    fn messages_are_refused_as_the_shared_cases_say() {
        for case in cases("refused") {
            let message = case["message"].as_str().unwrap();
            let token = case["token"].as_str().unwrap_or_default();
            let expected = match case["flaw"].as_str().unwrap() {
                "broken" => Flaw::Placeholder,
                "keyword" => Flaw::Plural(PluralFlaw::Keyword),
                "selector" => Flaw::Plural(PluralFlaw::Selector(token)),
                "branch" => Flaw::Plural(PluralFlaw::Branch(token)),
                "twice" => Flaw::Plural(PluralFlaw::Twice(token)),
                "missing_other" => Flaw::Plural(PluralFlaw::MissingOther),
                "too_many" => Flaw::Plural(PluralFlaw::TooMany),
                "nested" => Flaw::Plural(PluralFlaw::Nested),
                "placeholder" => Flaw::Plural(PluralFlaw::Placeholder),
                "unclosed" => Flaw::Plural(PluralFlaw::Unclosed),
                "stray" => Flaw::Plural(PluralFlaw::Stray),
                "trailing" => Flaw::Plural(PluralFlaw::Trailing),
                "padded" => Flaw::Plural(PluralFlaw::Padded(token)),
                other => panic!("an unknown flaw in the cases: {other}"),
            };
            assert_eq!(arguments(message), Err(expected), "{case}");
            if let Flaw::Plural(flaw) = expected {
                assert!(flaw.sentence().ends_with('.'), "{case}");
            }
            // Refused, but rendered all the same.
            let _ = render(message, &[("n", "1"), ("m", "2")], Some(&Rules::of("ru")));
        }
        for case in cases("accepted") {
            let message = case["message"].as_str().unwrap();
            let names: Vec<&str> = case["arguments"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| n.as_str().unwrap())
                .collect();
            assert_eq!(arguments(message), Ok(names.clone()), "{case}");
            assert_eq!(argument_names(message), names, "{case}");
        }
    }

    #[test]
    fn each_refusal_says_what_to_change() {
        use PluralFlaw as P;
        assert!(P::MissingOther.sentence().contains("`other`"));
        assert!(P::Twice("one").sentence().contains("`one` twice"));
        let unknown = P::Selector("some").sentence();
        assert!(
            unknown.contains("`some`")
                && unknown.contains("`zero`, `one`, `two`, `few`, `many`, `other`"),
            "{unknown}"
        );
        assert!(P::Selector("").sentence().starts_with("Name each form"));
        assert!(P::Branch("=2").sentence().contains("`=2 {…}`"));
        assert!(P::Stray.sentence().contains("can't hold a `}`"));
        assert!(P::Trailing.sentence().contains("can't hold a `}`"));
        assert!(P::Nested.sentence().contains("another plural"));
        assert!(P::TooMany.sentence().contains("at most 12"));
        assert_eq!(P::Padded("=007").sentence(), "Write `=7`, not `=007`.");
        assert_eq!(P::Padded("=00").sentence(), "Write `=0`, not `=00`.");
    }

    #[test]
    fn a_name_is_lower_case_letters_digits_and_underscores() {
        for name in ["n", "_", "_private1", "a_b_c", &"a".repeat(64)] {
            assert!(is_argument_name(name), "{name}");
        }
        for name in [
            "",
            "N",
            "nA",
            "aB1",
            "1a",
            "a-b",
            "a b",
            "é",
            "nÉ",
            &"a".repeat(65),
        ] {
            assert!(!is_argument_name(name), "{name}");
        }
    }

    #[test]
    fn a_number_is_one_to_eighteen_digits() {
        assert_eq!(number("0"), Some(0));
        assert_eq!(number("007"), Some(7));
        assert_eq!(number("999999999999999999"), Some(999_999_999_999_999_999));
        for value in ["", "1000000000000000000", "-1", "1.5", "１", "1 "] {
            assert_eq!(number(value), None, "{value}");
        }
        // `=N` is 1 to 9 digits, whatever it would fit in.
        assert_eq!(
            selector("=999999999"),
            Some((Selector::Exactly(999_999_999), false))
        );
        assert_eq!(selector("=70000"), Some((Selector::Exactly(70_000), false)));
        assert_eq!(selector("=1000000000"), None);
        assert_eq!(selector("=007"), Some((Selector::Exactly(7), true)));
        assert_eq!(selector("=0"), Some((Selector::Exactly(0), false)));
        assert_eq!(selector("="), None);
    }

    #[test]
    fn only_a_well_formed_plural_is_one() {
        let message =
            "{actor} has {count, plural, one {# file for {who}} other {# files in {place}}} {{x}";
        assert!(has_plural(message));
        assert!(!has_plural("{count} plural {{count, plural, other {x}}"));
        assert!(!has_plural("{count, plural, one {x}}"));
        assert_eq!(plurals(message).count(), 1);
        assert_eq!(
            plurals("{a, plural, other {x}} {b, plural, =1 {y} other {z}}")
                .map(|p| (p.name, p.branches().len()))
                .collect::<Vec<_>>(),
            [("a", 1), ("b", 2)]
        );
    }

    /// Text made of what the format reads, so that plurals whole and
    /// broken come up often.
    fn message_like() -> impl Strategy<Value = String> {
        let part = prop_oneof![
            Just("{".to_owned()),
            Just("}".to_owned()),
            Just("{{".to_owned()),
            Just("#".to_owned()),
            Just(",".to_owned()),
            Just(" ".to_owned()),
            Just("plural".to_owned()),
            Just("{n, plural, ".to_owned()),
            Just("one {".to_owned()),
            Just("other {".to_owned()),
            Just("few".to_owned()),
            Just("=1".to_owned()),
            Just("=".to_owned()),
            Just("n".to_owned()),
            Just("{m}".to_owned()),
            Just("é".to_owned()),
            Just("файл".to_owned()),
            Just("😀".to_owned()),
            "[a-z0-9_ \n\t]{0,4}",
            any::<char>().prop_map(String::from),
        ];
        prop::collection::vec(part, 0..24).prop_map(|parts| parts.concat())
    }

    proptest! {
        /// Whatever a message says, rendering it ends without a panic,
        /// and all three readers agree on it.
        #[test]
        fn any_text_is_rendered(message in message_like(), n in "[0-9a-z]{0,3}") {
            let rules = Rules::of("ru");
            let args = [("n", n.as_str()), ("m", "M")];
            let rendered = render(&message, &args, Some(&rules));
            let _ = render(&message, &[], None);
            if !message.contains('{') {
                prop_assert_eq!(&rendered, &message);
            }
            // Every piece is a part of the message, in order.
            let whole: usize = pieces(&message).map(|p| match p {
                Piece::Text(t) => t.len(),
                Piece::Brace => 2,
                Piece::Argument { raw, .. } | Piece::Open { raw, .. } => raw.len(),
                Piece::Plural(plural) => plural.raw.len(),
            }).sum();
            prop_assert_eq!(whole, message.len());
            let names = argument_names(&message);
            if let Ok(strict) = arguments(&message) {
                prop_assert_eq!(strict, names);
            }
        }

        #[test]
        fn arbitrary_text_is_rendered(message in any::<String>()) {
            let rendered = render(&message, &[("n", "2")], Some(&Rules::of("en")));
            if !message.contains('{') {
                prop_assert_eq!(rendered, message);
            }
        }
    }
}

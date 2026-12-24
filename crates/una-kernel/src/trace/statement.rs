//! What a statement's span is called: its verb and its table.
//!
//! The name is made of words from the statement that can't be values:
//! strings, comments and numbers are skipped, and only a plain identifier
//! where SQL puts a table is taken for one. A statement that isn't
//! understood is named by its verb, or `SQL`.

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Name {
    pub(super) verb: &'static str,
    pub(super) table: Option<String>,
}

/// The verbs that change or read rows, which a `WITH` can stand before.
const ROWS: &[&str] = &["SELECT", "INSERT", "UPDATE", "DELETE", "MERGE"];
const OTHERS: &[&str] = &[
    "ALTER",
    "ANALYZE",
    "BEGIN",
    "CALL",
    "COMMIT",
    "COPY",
    "CREATE",
    "DO",
    "DROP",
    "EXPLAIN",
    "LISTEN",
    "LOCK",
    "NOTIFY",
    "REFRESH",
    "RELEASE",
    "RESET",
    "ROLLBACK",
    "SAVEPOINT",
    "SET",
    "SHOW",
    "TRUNCATE",
    "UNLISTEN",
    "VACUUM",
    "VALUES",
];
/// Functions with a `FROM` among their arguments: `EXTRACT(EPOCH FROM at)`.
const TAKE_FROM: &[&str] = &["extract", "overlay", "position", "substring", "trim"];

pub(super) fn name(sql: &str) -> Name {
    let mut words = Words::new(sql);
    let Some(first) = words.next().and_then(Word::plain) else {
        return Name {
            verb: "SQL",
            table: None,
        };
    };
    let verb = if first.eq_ignore_ascii_case("WITH") {
        // The statement the CTEs are for is the one outside parentheses.
        words
            .by_ref()
            .filter(|word| word.depth == 0)
            .find_map(|word| known(ROWS, word.plain()?))
    } else {
        known(ROWS, first).or_else(|| known(OTHERS, first))
    };
    let Some(verb) = verb else {
        return Name {
            verb: "SQL",
            table: None,
        };
    };
    let table = match verb {
        "SELECT" | "DELETE" => after(words, "FROM"),
        "INSERT" | "MERGE" => after(words, "INTO"),
        "UPDATE" => words.next().and_then(|word| target(&mut words, word)),
        _ => None,
    };
    Name { verb, table }
}

fn known(verbs: &[&'static str], word: &str) -> Option<&'static str> {
    verbs
        .iter()
        .copied()
        .find(|verb| verb.eq_ignore_ascii_case(word))
}

/// The table named after `keyword`: outside parentheses if there is one,
/// otherwise the first in them (`SELECT EXISTS (SELECT 1 FROM posts)`).
fn after(mut words: Words<'_>, keyword: &str) -> Option<String> {
    let mut nested = None;
    let mut before = "";
    while let Some(word) = words.next() {
        let last = std::mem::replace(&mut before, word.text);
        // `a IS DISTINCT FROM b` compares two values.
        if !word.is(keyword) || word.argument || last.eq_ignore_ascii_case("DISTINCT") {
            continue;
        }
        let Some(next) = words.next() else { break };
        let Some(table) = target(&mut words, next) else {
            continue;
        };
        // A function's rows aren't a table's; after INTO, what's in the
        // parentheses are its columns.
        if keyword == "FROM" && words.calls() {
            continue;
        }
        if word.depth == 0 {
            return Some(table);
        }
        nested.get_or_insert(table);
    }
    nested
}

/// The table `word` is, if it is a name: `ONLY` is passed over.
fn target(words: &mut Words<'_>, word: Word<'_>) -> Option<String> {
    let word = if word.is("ONLY") { words.next()? } else { word };
    word.plain().map(str::to_ascii_lowercase)
}

#[derive(Debug, Clone, Copy)]
struct Word<'a> {
    /// A word with its schema (`public.posts`), or one character of
    /// anything else.
    text: &'a str,
    word: bool,
    /// How many parentheses it is in.
    depth: usize,
    /// Whether it is an argument of one of [`TAKE_FROM`].
    argument: bool,
}

impl<'a> Word<'a> {
    fn plain(self) -> Option<&'a str> {
        self.word.then_some(self.text)
    }

    fn is(self, keyword: &str) -> bool {
        self.word && self.text.eq_ignore_ascii_case(keyword)
    }
}

/// A statement's words and punctuation, without its strings, numbers,
/// parameters and comments.
struct Words<'a> {
    rest: &'a str,
    /// For each open parenthesis, whether one of [`TAKE_FROM`] opened it.
    open: Vec<bool>,
    last: &'a str,
}

impl<'a> Words<'a> {
    fn new(sql: &'a str) -> Self {
        Self {
            rest: sql,
            open: Vec::new(),
            last: "",
        }
    }

    /// Whether a parenthesis comes next, so the last word is a function.
    fn calls(&self) -> bool {
        self.rest.trim_start().starts_with('(')
    }

    /// Drops everything up to and including `end`, or all of it.
    fn skip_past(&mut self, from: usize, end: &str) {
        let rest = self.rest.get(from..).unwrap_or("");
        self.rest = rest.find(end).map_or("", |at| &rest[at + end.len()..]);
    }

    fn word(&self, text: &'a str, word: bool) -> Word<'a> {
        Word {
            text,
            word,
            depth: self.open.len(),
            argument: self.open.last().copied().unwrap_or(false),
        }
    }
}

impl<'a> Iterator for Words<'a> {
    type Item = Word<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            self.rest = self.rest.trim_start();
            let first = self.rest.chars().next()?;
            match first {
                '\'' => self.skip_past(1, "'"),
                '-' if self.rest.starts_with("--") => self.skip_past(2, "\n"),
                '/' if self.rest.starts_with("/*") => self.skip_past(2, "*/"),
                '$' => {
                    // `$1`, or a string between two `$tag$`.
                    let tag = self.rest[1..]
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .map_or(self.rest.len(), |at| at + 1);
                    if self.rest[tag..].starts_with('$') {
                        let tag = &self.rest[..=tag];
                        self.skip_past(tag.len(), tag);
                    } else {
                        self.rest = &self.rest[tag..];
                    }
                }
                c if c.is_ascii_digit() => {
                    let end = self
                        .rest
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                        .unwrap_or(self.rest.len());
                    self.rest = &self.rest[end..];
                }
                c if c.is_ascii_alphabetic() || c == '_' => {
                    let end = self
                        .rest
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                        .unwrap_or(self.rest.len());
                    let (text, rest) = self.rest.split_at(end);
                    self.rest = rest;
                    self.last = text;
                    return Some(self.word(text, true));
                }
                c => {
                    let (text, rest) = self.rest.split_at(c.len_utf8());
                    self.rest = rest;
                    if c == '(' {
                        let takes = TAKE_FROM
                            .iter()
                            .any(|function| function.eq_ignore_ascii_case(self.last));
                        self.open.push(takes);
                    } else if c == ')' {
                        self.open.pop();
                    }
                    self.last = "";
                    return Some(self.word(text, false));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(sql: &str) -> String {
        let Name { verb, table } = name(sql);
        table.map_or_else(|| verb.to_owned(), |table| format!("{verb} {table}"))
    }

    #[test]
    fn statements_are_named_by_verb_and_table() {
        for (sql, expected) in [
            ("SELECT id FROM posts WHERE id = $1", "SELECT posts"),
            ("select 1", "SELECT"),
            ("  \n INSERT INTO outbox (id) VALUES ($1)", "INSERT outbox"),
            ("UPDATE ONLY public.Jobs SET a = 1", "UPDATE public.jobs"),
            ("DELETE FROM jobs WHERE id = $1", "DELETE jobs"),
            ("BEGIN", "BEGIN"),
            ("COMMIT", "COMMIT"),
            ("SELECT pg_notify('una_jobs', '')", "SELECT"),
            ("SELECT * FROM unnest($1::bigint[]) AS u (id)", "SELECT"),
            (
                "SELECT EXISTS (SELECT 1 FROM friends WHERE a = $1)",
                "SELECT friends",
            ),
            (
                "SELECT EXTRACT(EPOCH FROM created_at) FROM outbox",
                "SELECT outbox",
            ),
            ("SELECT extract(epoch FROM created_at)", "SELECT"),
            ("SELECT a IS DISTINCT FROM b FROM posts", "SELECT posts"),
            (
                "SELECT (SELECT count(*) FROM likes), p.id FROM posts p",
                "SELECT posts",
            ),
            (
                "WITH seen AS (SELECT id FROM reads), x AS (DELETE FROM y RETURNING id)
                 INSERT INTO marks (id) SELECT id FROM seen",
                "INSERT marks",
            ),
            ("MERGE INTO quotas q USING x ON true", "MERGE quotas"),
            ("SET application_name = 'ana'", "SET"),
            ("ana@example.com", "SQL"),
            ("", "SQL"),
        ] {
            assert_eq!(named(sql), expected, "{sql}");
        }
    }

    #[test]
    fn nothing_written_as_a_value_is_in_a_name() {
        for sql in [
            "SELECT 'from secret' FROM posts",
            "SELECT 'it''s from secret' FROM posts",
            "SELECT $$ from secret $$ FROM posts",
            "SELECT $q$ from secret $q$ FROM posts",
            "SELECT 1 -- from secret\n FROM posts",
            "SELECT 1 /* from secret */ FROM posts",
            "SELECT 1234 FROM posts WHERE a = 'secret'",
        ] {
            assert_eq!(named(sql), "SELECT posts", "{sql}");
        }
        for sql in [
            "SELECT 1 FROM 'secret'",
            "DELETE FROM",
            "SELECT 'secret",
            "SELECT $q",
        ] {
            assert!(!named(sql).contains("secret"), "{sql}");
        }
    }
}

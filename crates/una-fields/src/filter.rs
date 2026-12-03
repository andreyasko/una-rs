//! Finding profiles by their fields: the `where` conditions of
//! `GET /people` and `GET /search/profiles`, resolved against the
//! definitions as they are now into the arrays identity's and search's
//! queries bind ([`FieldFilter`]).
//!
//! A condition is `<field>:<op>:<value>`:
//!
//! - `eq`: one value. A line of text (compared exactly as stored, case
//!   included, after trimming what was sent), a list
//!   value (select, radio, and one of a multi-choice field's), a number, a
//!   boolean (`true`, `false`) or a date (`YYYY-MM-DD`, years 1 to 9999).
//! - `any`: list values, comma-separated, at most [`MAX_ANY_VALUES`]; a
//!   profile with any one of them matches.
//! - `range`: `lo..hi`, inclusive, either end left out but not both, of a
//!   number, a date or a date and time (RFC 3339).
//! - `age`: `lo..hi` whole years (a date), as a birthday's owner's age on
//!   today's UTC date, either end left out but not both.
//!
//! Whether a value may match goes by the definition as it is now, never by
//! what was stored with the value: the field must be searchable and shown
//! on profiles (in their information or on their card), and the
//! value's audience (its own where its owner may choose, the field's
//! otherwise) must be public, or for members when the viewer is signed in.
//! Values for followers, friends or their owner alone never match, for
//! anyone, staff and the owner included: a search would reveal them.
//!
//! Conditions on one single-valued field that leave no value (two `eq`,
//! disjoint ranges) make the filter match no one, answered without a query.

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Datelike, Months, NaiveDate, Utc};
use una_core::Id;
use una_identity::{
    FieldAudience, FieldFilter, FilterRequest, ProfileKind, Reach, Wanted, filter_problem,
};
use una_kernel::http::{ApiError, ApiResult};

use crate::defs::{FieldDef, FieldDisplay, FieldForm, FieldType, Snapshot};

/// Values one `any` condition may list.
pub const MAX_ANY_VALUES: usize = 20;
/// Bytes of a text value `eq` compares: longer stored values aren't in the
/// index the queries walk, and no one types a longer one to search for.
pub const MAX_EQ_TEXT_BYTES: usize = 256;
/// Years an `age` bound may be.
const MAX_AGE: u32 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    Any,
    Range,
    Age,
}

impl Op {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "eq" => Self::Eq,
            "any" => Self::Any,
            "range" => Self::Range,
            "age" => Self::Age,
            _ => return None,
        })
    }

    fn applies_to(self, field_type: FieldType) -> bool {
        use FieldType as T;
        match self {
            Self::Eq => matches!(
                field_type,
                T::Text
                    | T::Number
                    | T::Date
                    | T::Boolean
                    | T::Select
                    | T::Radio
                    | T::MultiSelect
                    | T::Checkboxes
            ),
            Self::Any => field_type.is_choice(),
            Self::Range => matches!(field_type, T::Number | T::Date | T::Datetime),
            Self::Age => field_type == T::Date,
        }
    }
}

/// `where` conditions as one [`FieldFilter`], or the first one's problem.
pub(crate) fn resolve(
    snapshot: &Snapshot,
    request: &FilterRequest<'_>,
    today: NaiveDate,
) -> ApiResult<FieldFilter> {
    let forms: Vec<FieldForm> = match request.kind {
        Some(kind) => FieldForm::of(kind).into_iter().collect(),
        None => vec![FieldForm::Person, FieldForm::Organization],
    };
    let mut filter = FieldFilter::default();
    // The conditions to test, and where each single-valued field's is.
    let mut conditions: Vec<(Id, Reach, Narrowed)> = Vec::new();
    let mut allowed: HashMap<Id, usize> = HashMap::new();
    let mut form = None;
    for (i, condition) in request.conditions.iter().enumerate() {
        let invalid = |code: &'static str, message: &str| -> ApiError {
            filter_problem("invalid_filter", i, code, message.to_owned())
        };
        let (def, op, value) = parse_condition(snapshot, &forms, i, condition)?;
        match form {
            None => form = Some(def.form),
            Some(form) if form != def.form => {
                return Err(invalid(
                    "mixed_kinds",
                    "Name fields of one kind of profile: no profile has both.",
                ));
            }
            Some(_) => {}
        }
        let reach = reach(def, request);
        let wanted = wanted(snapshot, def, op, value, today).map_err(|(code, message)| {
            if code == "too_many_values" {
                filter_problem("too_many_filters", i, code, message)
            } else {
                invalid(code, &message)
            }
        })?;
        // A field with one value per profile gets one condition, what all
        // of its conditions allow together; a multi-choice field gets each.
        if def.field_type.is_multi() {
            conditions.push((def.id, reach, Narrowed::Each(wanted)));
        } else {
            match allowed.get_mut(&def.id) {
                Some(&mut at) => {
                    if let Narrowed::Together(field) = &mut conditions[at].2
                        && !field.narrow(&wanted)
                    {
                        filter.impossible = true;
                    }
                }
                None => {
                    let mut field = Allowed::default();
                    if !field.narrow(&wanted) {
                        filter.impossible = true;
                    }
                    allowed.insert(def.id, conditions.len());
                    conditions.push((def.id, reach, Narrowed::Together(field)));
                }
            }
        }
    }
    for (i, (field, reach, narrowed)) in conditions.into_iter().enumerate() {
        let wanted = match narrowed {
            Narrowed::Each(wanted) => wanted,
            Narrowed::Together(allowed) => allowed.wanted(),
        };
        for wanted in wanted {
            filter.push(i, field, wanted, reach);
        }
    }
    filter.kind = form.map(|form| match form {
        FieldForm::Person => ProfileKind::Person,
        FieldForm::Organization => ProfileKind::Organization,
    });
    Ok(filter)
}

/// A condition's field, operator and value, or its problem.
fn parse_condition<'s>(
    snapshot: &'s Snapshot,
    forms: &[FieldForm],
    i: usize,
    condition: &'s str,
) -> ApiResult<(&'s FieldDef, Op, &'s str)> {
    let invalid = |code: &'static str, message: &str| -> ApiError {
        filter_problem("invalid_filter", i, code, message.to_owned())
    };
    let mut parts = condition.splitn(3, ':');
    let (Some(name), Some(op), Some(value)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(invalid(
            "malformed",
            "Write a condition as `<field>:<op>:<value>`.",
        ));
    };
    let Some(op) = Op::parse(op) else {
        return Err(invalid(
            "unknown_operator",
            "Use `eq`, `any`, `range` or `age`.",
        ));
    };
    let Some(def) = forms.iter().find_map(|f| snapshot.field(*f, name)) else {
        return Err(filter_problem(
            "unknown_field",
            i,
            "unknown_field",
            "No field these profiles have is called that.",
        ));
    };
    // Only fields profiles show (in their information or on their
    // card): a hidden one can't be narrowed down by searching either.
    if !def.searchable || !(def.shown_in(FieldDisplay::Info) || def.shown_in(FieldDisplay::Card)) {
        return Err(filter_problem(
            "field_not_searchable",
            i,
            "field_not_searchable",
            "Profiles can't be found by this field.",
        ));
    }
    if !op.applies_to(def.field_type) {
        return Err(filter_problem(
            "unsupported_operator",
            i,
            "unsupported_operator",
            format!(
                "A `{}` field can't be searched with this operator.",
                def.field_type.as_str()
            ),
        ));
    }
    Ok((def, op, value))
}

/// A condition to test: a multi-choice field's as given, or what a
/// single-valued field's conditions allow together.
enum Narrowed {
    Each(Vec<Wanted>),
    Together(Allowed),
}

/// What one single-valued field's conditions allow together: a value of
/// each set given and inside every range. When nothing is left, no profile
/// can meet them all.
#[derive(Debug, Default)]
struct Allowed {
    texts: Option<BTreeSet<String>>,
    bool: Option<bool>,
    numbers: (Option<f64>, Option<f64>),
    dates: (Option<NaiveDate>, Option<NaiveDate>),
    times: (Option<DateTime<Utc>>, Option<DateTime<Utc>>),
}

impl Allowed {
    /// The values a profile's must be one of: the texts left, or one entry
    /// for a boolean or the range left.
    fn wanted(self) -> Vec<Wanted> {
        if let Some(texts) = self.texts {
            return texts.into_iter().map(Wanted::Text).collect();
        }
        if let Some(value) = self.bool {
            return vec![Wanted::Bool(value)];
        }
        let (n, d, t) = (self.numbers, self.dates, self.times);
        if n.0.is_some() || n.1.is_some() {
            vec![Wanted::Number(n.0, n.1)]
        } else if d.0.is_some() || d.1.is_some() {
            vec![Wanted::Date(d.0, d.1)]
        } else {
            vec![Wanted::Time(t.0, t.1)]
        }
    }

    /// Narrows by one condition's values (alternatives); `false` once
    /// nothing is left.
    fn narrow(&mut self, wanted: &[Wanted]) -> bool {
        fn within<T: PartialOrd + Copy>(
            range: &mut (Option<T>, Option<T>),
            lo: Option<T>,
            hi: Option<T>,
        ) -> bool {
            range.0 = match (range.0, lo) {
                (Some(a), Some(b)) => Some(if b > a { b } else { a }),
                (a, b) => a.or(b),
            };
            range.1 = match (range.1, hi) {
                (Some(a), Some(b)) => Some(if b < a { b } else { a }),
                (a, b) => a.or(b),
            };
            !matches!(*range, (Some(lo), Some(hi)) if lo > hi)
        }
        let texts: BTreeSet<String> = wanted
            .iter()
            .filter_map(|w| match w {
                Wanted::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        if !texts.is_empty() {
            let left: BTreeSet<String> = match self.texts.take() {
                Some(before) => before.intersection(&texts).cloned().collect(),
                None => texts,
            };
            let any = !left.is_empty();
            self.texts = Some(left);
            return any;
        }
        match wanted {
            [Wanted::Bool(value)] => {
                let same = self.bool.is_none_or(|before| before == *value);
                self.bool = Some(*value);
                same
            }
            [Wanted::Number(lo, hi)] => within(&mut self.numbers, *lo, *hi),
            [Wanted::Date(lo, hi)] => within(&mut self.dates, *lo, *hi),
            [Wanted::Time(lo, hi)] => within(&mut self.times, *lo, *hi),
            _ => true,
        }
    }
}

/// Which stored values of `def` may match for the viewer, by the
/// definition as it is now ([`FieldDef::audience_of`]).
fn reach(def: &FieldDef, request: &FilterRequest<'_>) -> Reach {
    // A field shown only to some roles is found only by them.
    if !def.visible_to.is_empty() && !def.visible_to.iter().any(|r| request.roles.contains(r)) {
        return Reach::Nothing;
    }
    if def.audience_choosable {
        return if request.signed_in {
            Reach::Members
        } else {
            Reach::Public
        };
    }
    match def.audience_default {
        FieldAudience::Public => Reach::Every,
        FieldAudience::Members if request.signed_in => Reach::Every,
        _ => Reach::Nothing,
    }
}

type Refusal = (&'static str, String);

fn refuse<T>(code: &'static str, message: &str) -> Result<T, Refusal> {
    Err((code, message.to_owned()))
}

/// What a value must be to meet the condition: one entry, or for `any`
/// one per value listed.
fn wanted(
    snapshot: &Snapshot,
    def: &FieldDef,
    op: Op,
    value: &str,
    today: NaiveDate,
) -> Result<Vec<Wanted>, Refusal> {
    let choice = |value: &str| -> Result<Wanted, Refusal> {
        let listed = def
            .list
            .as_deref()
            .and_then(|key| snapshot.list(key))
            .is_some_and(|list| list.contains(value));
        if listed {
            Ok(Wanted::Text(value.to_owned()))
        } else {
            refuse("not_a_choice", "Use one of the field's values.")
        }
    };
    Ok(match op {
        Op::Eq => vec![match def.field_type {
            FieldType::Text => {
                let text = value.trim();
                if text.is_empty() {
                    return refuse("invalid_value", "Give a value.");
                }
                if text.len() > MAX_EQ_TEXT_BYTES {
                    return refuse("too_long", "Search for a shorter value.");
                }
                Wanted::Text(text.to_owned())
            }
            FieldType::Number => {
                let n = number(value)?;
                Wanted::Number(Some(n), Some(n))
            }
            FieldType::Date => {
                let d = date(value)?;
                Wanted::Date(Some(d), Some(d))
            }
            FieldType::Boolean => match value {
                "true" => Wanted::Bool(true),
                "false" => Wanted::Bool(false),
                _ => return refuse("invalid_value", "Give `true` or `false`."),
            },
            _ => choice(value)?,
        }],
        Op::Any => {
            let mut values: Vec<&str> = value.split(',').collect();
            if values.len() > MAX_ANY_VALUES {
                return Err((
                    "too_many_values",
                    format!("List at most {MAX_ANY_VALUES} values."),
                ));
            }
            values.sort_unstable();
            values.dedup();
            values.into_iter().map(choice).collect::<Result<_, _>>()?
        }
        Op::Range => {
            let (lo, hi) = bounds(value)?;
            vec![match def.field_type {
                FieldType::Number => {
                    let (lo, hi) = (lo.map(number).transpose()?, hi.map(number).transpose()?);
                    ordered(lo, hi)?;
                    Wanted::Number(lo, hi)
                }
                FieldType::Date => {
                    let (lo, hi) = (lo.map(date).transpose()?, hi.map(date).transpose()?);
                    ordered(lo, hi)?;
                    Wanted::Date(lo, hi)
                }
                _ => {
                    let (lo, hi) = (lo.map(time).transpose()?, hi.map(time).transpose()?);
                    ordered(lo, hi)?;
                    Wanted::Time(lo, hi)
                }
            }]
        }
        Op::Age => {
            let (lo, hi) = bounds(value)?;
            let (lo, hi) = (lo.map(years).transpose()?, hi.map(years).transpose()?);
            ordered(lo, hi)?;
            let (born_from, born_until) = born_between(today, lo, hi);
            // An end that falls outside the years dates have.
            let outside = |d: Option<NaiveDate>, given: Option<u32>| {
                given.is_some() && !d.is_some_and(|d| YEARS.contains(&d.year()))
            };
            if outside(born_from, hi) || outside(born_until, lo) {
                return refuse("invalid_value", "Give an age within the years dates have.");
            }
            vec![Wanted::Date(born_from, born_until)]
        }
    })
}

/// `lo..hi`, either end left out but not both.
fn bounds(value: &str) -> Result<(Option<&str>, Option<&str>), Refusal> {
    let Some((lo, hi)) = value.split_once("..") else {
        return refuse("malformed", "Write a range as `lo..hi`.");
    };
    let (lo, hi) = (
        Some(lo).filter(|s| !s.is_empty()),
        Some(hi).filter(|s| !s.is_empty()),
    );
    if lo.is_none() && hi.is_none() {
        return refuse("empty_range", "Give at least one end of the range.");
    }
    Ok((lo, hi))
}

fn ordered<T: PartialOrd>(lo: Option<T>, hi: Option<T>) -> Result<(), Refusal> {
    match (lo, hi) {
        (Some(lo), Some(hi)) if lo > hi => {
            refuse("min_above_max", "The low end is above the high end.")
        }
        _ => Ok(()),
    }
}

fn number(text: &str) -> Result<f64, Refusal> {
    match text.parse::<f64>() {
        Ok(n) if n.is_finite() => Ok(n),
        _ => refuse("invalid_value", "Give a number."),
    }
}

/// Years a date or a date and time may have: what values may have, and
/// what the database can take.
const YEARS: std::ops::RangeInclusive<i32> = 1..=9999;

fn date(text: &str) -> Result<NaiveDate, Refusal> {
    match NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        Ok(d) if YEARS.contains(&d.year()) => Ok(d),
        _ => refuse(
            "invalid_value",
            "Give a date as `YYYY-MM-DD`, from year 1 to 9999.",
        ),
    }
}

fn time(text: &str) -> Result<DateTime<Utc>, Refusal> {
    match DateTime::parse_from_rfc3339(text).map(|t| t.with_timezone(&Utc)) {
        Ok(t) if YEARS.contains(&t.year()) => Ok(t),
        _ => refuse(
            "invalid_value",
            "Give a date and time as RFC 3339, from year 1 to 9999.",
        ),
    }
}

fn years(text: &str) -> Result<u32, Refusal> {
    match text.parse::<u32>() {
        Ok(n) if n <= MAX_AGE => Ok(n),
        _ => refuse("invalid_value", "Give an age in whole years."),
    }
}

/// The birthdays of people aged `lo` to `hi` whole years on `today`, both
/// included, as `NaiveDate::years_since` counts them (a birthday on the
/// 29th of February comes on the 1st of March in other years).
fn born_between(
    today: NaiveDate,
    lo: Option<u32>,
    hi: Option<u32>,
) -> (Option<NaiveDate>, Option<NaiveDate>) {
    let years_ago = |n: u32| today.checked_sub_months(Months::new(n.saturating_mul(12)));
    // At least `lo`: born on or before today `lo` years ago.
    let until = lo.and_then(years_ago);
    // At most `hi`: born after today `hi + 1` years ago.
    let from = hi
        .and_then(|hi| years_ago(hi.saturating_add(1)))
        .and_then(|d| d.succ_opt());
    (from, until)
}

#[cfg(test)]
mod tests {
    use una_acl::RoleSet;
    use una_core::Id;

    use super::*;
    use crate::defs::FieldRules;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// What the queries match for a reach, as their SQL says it.
    fn matched(reach: Reach, stored: FieldAudience) -> bool {
        match reach {
            Reach::Every => true,
            Reach::Members => matches!(stored, FieldAudience::Public | FieldAudience::Members),
            Reach::Public => stored == FieldAudience::Public,
            Reach::Nothing => false,
        }
    }

    /// A value matches for a signed-in viewer exactly when the definition
    /// says it may be searched for, and for a guest only when it is also
    /// public by the definition as it is now.
    #[test]
    fn reach_is_what_the_definition_allows_now() {
        use FieldAudience as A;
        let all = [A::Public, A::Members, A::Followers, A::Friends, A::Private];
        let roles = RoleSet::guest();
        for choosable in [false, true] {
            for default in all {
                let def = FieldDef {
                    id: Id::from_raw(1),
                    form: FieldForm::Person,
                    name: "city".into(),
                    field_type: FieldType::Text,
                    list: None,
                    rules: FieldRules::default(),
                    pattern: None,
                    required: false,
                    unique: false,
                    displays: Vec::new(),
                    visible_to: Vec::new(),
                    audience_default: default,
                    audience_choosable: choosable,
                    searchable: true,
                    position: 0,
                    module: "custom".into(),
                };
                for signed_in in [false, true] {
                    let request = FilterRequest {
                        conditions: &[],
                        kind: None,
                        signed_in,
                        roles: &roles,
                    };
                    let reach = reach(&def, &request);
                    for stored in all {
                        let allowed = def.searchable_with(stored)
                            && (signed_in || def.audience_of(stored) == A::Public);
                        assert_eq!(
                            matched(reach, stored),
                            allowed,
                            "choosable {choosable}, default {default:?}, stored {stored:?}, signed in {signed_in}"
                        );
                    }
                }
            }
        }
    }

    /// Every birthday in the bounds is of an age in the range, as
    /// `years_since` counts it, and every one just outside isn't; leap
    /// days included.
    #[test]
    fn ages_become_the_birthdays_years_since_counts() {
        for today in [
            day(2026, 11, 17),
            day(2024, 2, 29),
            day(2025, 2, 28),
            day(2025, 3, 1),
        ] {
            for (lo, hi) in [(18, 18), (18, 30), (0, 0), (25, 99)] {
                let (from, until) = born_between(today, Some(lo), Some(hi));
                let (from, until) = (from.unwrap(), until.unwrap());
                let age = |born: NaiveDate| today.years_since(born).unwrap_or(0);
                let mut born = from - chrono::Days::new(3);
                while born <= until + chrono::Days::new(3) {
                    let inside = born >= from && born <= until;
                    let fits = born <= today && (lo..=hi).contains(&age(born));
                    assert_eq!(inside, fits, "today {today}, {lo}..{hi}, born {born}");
                    born = born.succ_opt().unwrap();
                }
            }
        }
        assert_eq!(born_between(day(2026, 11, 17), Some(18), None).0, None);
        assert_eq!(born_between(day(2026, 11, 17), None, Some(30)).1, None);
    }

    #[test]
    fn ranges_have_an_end_and_are_in_order() {
        assert_eq!(bounds("1..2").unwrap(), (Some("1"), Some("2")));
        assert_eq!(bounds("..2").unwrap(), (None, Some("2")));
        assert_eq!(bounds("1.5..").unwrap(), (Some("1.5"), None));
        assert_eq!(bounds("..").unwrap_err().0, "empty_range");
        assert_eq!(bounds("12").unwrap_err().0, "malformed");
        assert_eq!(ordered(Some(2), Some(1)).unwrap_err().0, "min_above_max");
        assert!(number("NaN").is_err() && number("inf").is_err() && number("x").is_err());
        assert!(date("2026-02-30").is_err() && date("17.11.2026").is_err());
        // Only years values may have, which the database takes too.
        for outside in ["-5000-01-01", "0000-01-01", "+10000-01-01", "12345-01-01"] {
            assert!(date(outside).is_err(), "{outside}");
        }
        assert!(date("0001-01-01").is_ok() && date("9999-12-31").is_ok());
        assert!(time("0000-01-01T00:00:00Z").is_err());
        assert!(time("2026-11-17T10:00:00Z").is_ok() && time("2026-11-17").is_err());
        assert!(years("201").is_err() && years("-1").is_err() && years("30").is_ok());
    }
}

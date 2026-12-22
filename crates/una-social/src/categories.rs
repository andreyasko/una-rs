//! How many items each of a kind's categories holds, as the menu beside its
//! list shows them.
//!
//! A count is what the list would show the viewer with the category chosen
//! and nothing else: the same visibility, whatever the tab, the filters or
//! the words. It is bounded, as a page's queries are: past [`MOST`] it says
//! there are more, and it looks through at most [`READ`] of a category's
//! items, so a guest on a site that is mostly for its members costs no scan.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::{Postgres, QueryBuilder};
use una_content::{ViewerCtx, push_visible};
use una_core::{Id, Result};
use una_kernel::AppState;

/// The most a count says; one more item and it says there are more.
const MOST: i64 = 99;
/// How many of a category's latest items are looked through.
const READ: i64 = 500;

/// How many of a category's items the viewer may see.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[schema(as = CategoryCount)]
pub struct Counted {
    /// Its items the viewer may see, those of its subcategories too, up to
    /// 99. The tab, filters and words of a list don't change it.
    pub count: i64,
    /// There are more, or may be, as only a category's latest 500 are looked
    /// through: show the count with a plus, and nothing for a count of 0.
    pub count_more: bool,
}

impl Counted {
    fn new(seen: i64, beyond: bool) -> Self {
        Self {
            count: seen.min(MOST),
            count_more: seen > MOST || beyond,
        }
    }

    /// The count of a category the viewer isn't shown: what they may still
    /// see in it, their own, but not that it holds items beyond those.
    #[must_use]
    pub fn hidden(self) -> Self {
        Self {
            count: self.count,
            count_more: self.count_more && self.count == MOST,
        }
    }

    /// The count of a category and those under it.
    pub fn sum(counts: impl IntoIterator<Item = Self>) -> Self {
        let (seen, more) = counts.into_iter().fold((0, false), |(seen, more), c| {
            (seen + c.count, more || c.count_more)
        });
        Self::new(seen, more)
    }
}

/// Where a kind keeps its categories and which are in each. The names go into
/// the SQL as they are, so they are written in code, never taken from a value.
#[derive(Debug, Clone, Copy)]
pub struct Tables {
    /// `content.kind` of the items: `post`.
    pub kind: &'static str,
    /// The table of categories: `post_categories`.
    pub categories: &'static str,
    /// The table of items, with an `id` and a `category_id`: `posts`.
    pub items: &'static str,
    /// The order its index on `category_id` has: `id DESC`.
    pub latest: &'static str,
}

/// How many items of each category, not those of its subcategories, the
/// viewer may see: one query, however many categories there are.
pub async fn counts(
    state: &AppState,
    ctx: &ViewerCtx,
    tables: Tables,
) -> Result<HashMap<Id, Counted>> {
    let Tables {
        kind,
        categories,
        items,
        latest,
    } = tables;
    let mut sql = QueryBuilder::<Postgres>::new(format!(
        "SELECT k.id, (SELECT count(*) FROM (SELECT 1 FROM \
         (SELECT i.id FROM {items} i WHERE i.category_id = k.id ORDER BY {latest} LIMIT {READ}) i \
         JOIN content c ON c.id = i.id WHERE c.state = 'published' AND c.kind = "
    ));
    sql.push_bind(kind).push(" AND ");
    push_visible(&mut sql, "c", ctx);
    sql.push(format!(
        " LIMIT {MOST} + 1) seen), \
         EXISTS (SELECT 1 FROM {items} i WHERE i.category_id = k.id ORDER BY {latest} OFFSET {READ} LIMIT 1) \
         FROM {categories} k"
    ));
    // The planner prices this by the category, as if each were read whole. On
    // a site with dozens it would compile the query first, which takes longer
    // than running it.
    let mut tx = state.db().ro().begin().await?;
    // Not prepared: Postgres counts a prepared SET once for each connection,
    // so how many statements a page costs would depend on which it got.
    sqlx::raw_sql("SET LOCAL jit = off")
        .execute(&mut *tx)
        .await?;
    let rows: Vec<(i64, i64, bool)> = sql.build_query_as().fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(rows
        .into_iter()
        .map(|(id, seen, beyond)| (Id::from_raw(id), Counted::new(seen, beyond)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::Counted;

    #[test]
    fn counts_stop_at_ninety_nine_and_say_so() {
        let counted = |count, count_more| Counted { count, count_more };
        assert_eq!(Counted::new(99, false), counted(99, false));
        assert_eq!(Counted::new(100, false), counted(99, true));
        // Fewer seen among those looked through than there may be.
        assert_eq!(Counted::new(3, true), counted(3, true));
        // One the viewer isn't shown says no more than what they see in it.
        assert_eq!(counted(3, true).hidden(), counted(3, false));
        assert_eq!(counted(99, true).hidden(), counted(99, true));
        // A category with its subcategories.
        let sum = |all: &[Counted]| Counted::sum(all.iter().copied());
        assert_eq!(sum(&[]), counted(0, false));
        assert_eq!(
            sum(&[counted(60, false), counted(39, false)]),
            counted(99, false)
        );
        assert_eq!(
            sum(&[counted(60, false), counted(40, false)]),
            counted(99, true)
        );
        assert_eq!(
            sum(&[counted(1, false), counted(2, true)]),
            counted(3, true)
        );
    }
}

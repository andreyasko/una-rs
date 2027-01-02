//! Categories: a tree of sections, each optionally limited to some roles.
//!
//! A discussion copies its category's limit (narrowed by every ancestor's)
//! into `content.allowed_roles`, so the shared visibility rule hides it
//! everywhere: lists, search, comments, reactions and notifications. UNA
//! checked the limit only on the category page and the discussion page.

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_content::ViewerCtx;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query, Valid};
use una_social::categories::{self, Counted};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::permissions;

const MAX_DEPTH: usize = 4;

/// Who sees every category and changes them: Studio's content part, or the
/// member permission a site may give any role.
const MANAGERS: [&str; 2] = [
    una_admin::permissions::CONTENT,
    permissions::MANAGE_CATEGORIES,
];

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_categories))
        .routes(routes!(list_admin_categories, create_category))
        .routes(routes!(update_category, delete_category))
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = DiscussionCategory)]
pub struct Category {
    pub id: Id,
    pub parent_id: Option<Id>,
    pub slug: String,
    pub name: String,
    pub description: String,
    /// Optional Lucide icon name (e.g. `megaphone`, `sparkles`).
    pub icon: Option<String>,
    /// Roles that see it and its discussions; absent for everyone.
    pub visible_to: Option<Vec<String>>,
    pub position: i32,
}

/// A category as the list of them gives it, with how much is in it.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = ListedDiscussionCategory)]
pub struct Listed {
    #[serde(flatten)]
    category: Category,
    #[serde(flatten)]
    counted: Counted,
}

const TABLES: categories::Tables = categories::Tables {
    kind: "discussion",
    categories: "discussion_categories",
    items: "discussions",
    latest: "i.last_activity_at DESC, i.id DESC",
};

/// Every category, loaded whole: sites have tens of them, not thousands.
pub(crate) struct Tree(Vec<Category>);

impl Tree {
    pub(crate) async fn load(conn: &mut PgConnection) -> Result<Self> {
        Ok(Self(
            sqlx::query_as!(
                Category,
                r#"SELECT id AS "id: Id", parent_id AS "parent_id: Id", slug::text AS "slug!", name,
                          description, icon, visible_to, position
                   FROM discussion_categories ORDER BY position, name"#
            )
            .fetch_all(conn)
            .await?,
        ))
    }

    pub(crate) fn get(&self, id: Id) -> Option<&Category> {
        self.0.iter().find(|c| c.id == id)
    }

    /// `id` and its ancestors, nearest first.
    fn lineage(&self, id: Id) -> Vec<&Category> {
        let mut chain = Vec::new();
        let mut next = self.get(id);
        while let Some(category) = next
            && chain.len() <= self.0.len()
        {
            chain.push(category);
            next = category.parent_id.and_then(|p| self.get(p));
        }
        chain
    }

    /// Roles that see `id`: those every limit on the way to the root
    /// allows. `None` when nothing limits it.
    pub(crate) fn effective(&self, id: Id) -> Option<Vec<String>> {
        self.lineage(id)
            .into_iter()
            .filter_map(|c| c.visible_to.as_ref())
            .fold(None, |acc: Option<Vec<String>>, limit| {
                Some(match acc {
                    None => limit.clone(),
                    Some(acc) => acc.into_iter().filter(|r| limit.contains(r)).collect(),
                })
            })
    }

    /// Whether the viewer's roles open the category, as its discussions
    /// are opened (`allowed_roles`): no permission sees past it, staff
    /// included, as no list shows what its audience leaves out.
    pub(crate) fn visible(&self, id: Id, ctx: &ViewerCtx) -> bool {
        self.effective(id)
            .is_none_or(|allowed| allowed.iter().any(|r| ctx.roles.contains(r)))
    }

    /// `id` and everything under it.
    pub(crate) fn subtree(&self, id: Id) -> Vec<Id> {
        let mut all = vec![id];
        let mut i = 0;
        while let Some(&current) = all.get(i) {
            for child in self.0.iter().filter(|c| c.parent_id == Some(current)) {
                if !all.contains(&child.id) {
                    all.push(child.id);
                }
            }
            i += 1;
        }
        all
    }
}

/// A category a new or moved discussion may go into, with the roles it
/// will be limited to. Holds a share lock on the categories so an admin
/// can't change the limits until the discussion is written.
pub(crate) async fn check_target(
    conn: &mut PgConnection,
    ctx: &ViewerCtx,
    category: Option<Id>,
) -> Result<Option<Vec<String>>> {
    let Some(id) = category else {
        return Ok(None);
    };
    sqlx::query!("LOCK TABLE discussion_categories IN SHARE MODE")
        .execute(&mut *conn)
        .await?;
    let tree = Tree::load(conn).await?;
    if tree.get(id).is_none() || !tree.visible(id, ctx) {
        return Err(Error::invalid(
            "category_id",
            "unknown_category",
            "That category doesn't exist.",
        ));
    }
    Ok(tree.effective(id))
}

/// The discussions under `root` whose limit isn't their category's.
async fn limited_otherwise(conn: &mut PgConnection, tree: &Tree, root: Id) -> Result<Vec<i64>> {
    let mut found = Vec::new();
    for id in tree.subtree(root) {
        let roles = tree.effective(id);
        found.extend(
            sqlx::query_scalar!(
                "SELECT c.id FROM discussions d JOIN content c ON c.id = d.id
                 WHERE d.category_id = $1 AND c.allowed_roles IS DISTINCT FROM $2",
                id.get(),
                roles.as_deref() as Option<&[String]>,
            )
            .fetch_all(&mut *conn)
            .await?,
        );
    }
    Ok(found)
}

/// Gives every discussion under `root` its category's current limit. The
/// ones it changes are held already (`una_content::hold_all`): it reads
/// their category after that, which an edit may have taken them out of.
async fn apply_limits(conn: &mut PgConnection, tree: &Tree, root: Id) -> Result<()> {
    for id in tree.subtree(root) {
        let roles = tree.effective(id);
        sqlx::query!(
            "UPDATE content c SET allowed_roles = $2 FROM discussions d
             WHERE d.id = c.id AND d.category_id = $1 AND c.allowed_roles IS DISTINCT FROM $2",
            id.get(),
            roles.as_deref() as Option<&[String]>,
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Categories the viewer may see, in display order, with how many discussions
/// they would find in each. Build the tree from `parent_id`.
#[utoipa::path(get, path = "/discussions/categories", tag = "discussions", operation_id = "listDiscussionCategories", security((), ("session" = []), ("bearer" = [])), responses((status = 200, body = Vec<Listed>)))]
async fn list_categories(
    State(state): State<AppState>,
    viewer: MaybeViewer,
) -> ApiResult<Json<Vec<Listed>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let tree = {
        let mut conn = state.db().ro().acquire().await?;
        Tree::load(&mut conn).await?
    };
    let counts = categories::counts(&state, &ctx, TABLES).await?;
    let listed = |category: &Category| Listed {
        // As the list does: a category shows its subcategories' discussions.
        counted: Counted::sum(tree.subtree(category.id).into_iter().filter_map(|id| {
            let counted = *counts.get(&id)?;
            Some(if tree.visible(id, &ctx) {
                counted
            } else {
                counted.hidden()
            })
        })),
        category: category.clone(),
    };
    let visible = tree.0.iter().filter(|c| tree.visible(c.id, &ctx));
    Ok(Json(visible.map(listed).collect()))
}

/// Every category, in display order, for whoever may change them: those
/// limited to roles the viewer doesn't have too, which
/// `listDiscussionCategories` leaves out. It says nothing of what is in them.
#[utoipa::path(get, path = "/admin/discussions/categories", tag = "discussions", operation_id = "listAdminDiscussionCategories", extensions(("x-una-permission" = json!(["studio.content", "discussions.manage_categories"]))), responses((status = 200, body = Vec<Category>), (status = 403, description = "`permission_denied` or `two_factor_required`.", body = Problem, content_type = "application/problem+json")))]
async fn list_admin_categories(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<Category>>> {
    una_admin::require_admin_any(&state, &viewer, &MANAGERS).await?;
    let mut conn = state.db().ro().acquire().await?;
    Ok(Json(Tree::load(&mut conn).await?.0))
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = DiscussionCategoryInput)]
pub struct CategoryInput {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Optional Lucide icon name (lowercase letters, digits, dashes).
    #[serde(default)]
    pub icon: Option<String>,
    pub parent_id: Option<Id>,
    /// Roles that see it; omit for everyone. An empty list leaves it to
    /// staff.
    pub visible_to: Option<Vec<String>>,
    #[serde(default)]
    pub position: i32,
}

impl Validate for CategoryInput {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let errors = category_errors(&self);
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }
}

fn category_errors(input: &CategoryInput) -> Vec<FieldError> {
    let mut errors = Vec::new();
    if !(1..=48).contains(&input.slug.len())
        || !input
            .slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        errors.push(FieldError::new(
            "slug",
            "invalid_slug",
            "Use 1 to 48 lowercase letters, digits or dashes.",
        ));
    }
    if !(1..=80).contains(&input.name.trim().chars().count()) {
        errors.push(FieldError::new(
            "name",
            "invalid_length",
            "Use 1 to 80 characters.",
        ));
    }
    if input.description.chars().count() > 500 {
        errors.push(FieldError::new(
            "description",
            "too_long",
            "Use at most 500 characters.",
        ));
    }
    if let Some(icon) = &input.icon
        && (!(1..=64).contains(&icon.len())
            || !icon
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
    {
        errors.push(FieldError::new(
            "icon",
            "invalid_icon",
            "Use 1 to 64 lowercase letters, digits or dashes.",
        ));
    }
    let role_ok = |r: &String| {
        (1..=32).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    };
    if let Some(roles) = &input.visible_to
        && (roles.len() > 16 || !roles.iter().all(role_ok))
    {
        errors.push(FieldError::new(
            "visible_to",
            "invalid_roles",
            "Use up to 16 role names.",
        ));
    }
    errors
}

/// The parent is real, isn't the category itself or under it, and the
/// tree stays shallow.
fn check_parent(tree: &Tree, id: Option<Id>, parent: Option<Id>) -> Result<()> {
    let Some(parent) = parent else {
        return Ok(());
    };
    let unknown = || Error::invalid("parent_id", "invalid_parent", "Choose another parent.");
    if tree.get(parent).is_none() {
        return Err(unknown());
    }
    let below = id.map_or(1, |id| {
        if tree.subtree(id).contains(&parent) {
            usize::MAX
        } else {
            depth_below(tree, id)
        }
    });
    if below == usize::MAX || tree.lineage(parent).len() + below > MAX_DEPTH {
        return Err(unknown());
    }
    Ok(())
}

/// Levels from `id` down to its deepest descendant, counting `id`.
fn depth_below(tree: &Tree, id: Id) -> usize {
    tree.subtree(id)
        .iter()
        .map(|d| {
            tree.lineage(*d)
                .iter()
                .position(|c| c.id == id)
                .map_or(1, |p| p + 1)
        })
        .max()
        .unwrap_or(1)
}

/// A transaction holding the categories, for the account that may change them.
async fn admin_tx(
    state: &AppState,
    viewer: &Viewer,
) -> Result<(sqlx::Transaction<'static, sqlx::Postgres>, Id)> {
    let account = una_admin::require_admin_change_any(state, viewer, &MANAGERS)
        .await?
        .account;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!("LOCK TABLE discussion_categories IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    Ok((tx, account))
}

/// Records a change to the categories in the audit log.
async fn audit_category(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: Id,
    ip: ClientIp,
    what: &str,
    id: Id,
) -> Result<()> {
    una_admin::audit_in(
        conn,
        state,
        account,
        ip,
        &format!("discussions.category_{what}"),
        &id.to_string(),
        serde_json::json!({}),
    )
    .await
}

#[utoipa::path(
    post, path = "/admin/discussions/categories", tag = "discussions", operation_id = "createDiscussionCategory", extensions(("x-una-permission" = json!(["studio.content", "discussions.manage_categories"]))),
    request_body = CategoryInput,
    responses((status = 201, body = Category), (status = 409, description = "`slug_taken`.", body = Problem, content_type = "application/problem+json")),
)]
async fn create_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(input): Valid<CategoryInput>,
) -> ApiResult<(StatusCode, Json<Category>)> {
    let (mut tx, account) = admin_tx(&state, &viewer).await?;
    check_parent(&Tree::load(&mut tx).await?, None, input.parent_id)?;
    let category = sqlx::query_as!(
        Category,
        r#"INSERT INTO discussion_categories (id, parent_id, slug, name, description, icon, visible_to, position)
           VALUES ($1, $2, $3::text, $4, $5, $6, $7, $8)
           RETURNING id AS "id: Id", parent_id AS "parent_id: Id", slug::text AS "slug!", name,
                     description, icon, visible_to, position"#,
        state.new_id()?.get(),
        input.parent_id.map(Id::get),
        input.slug,
        input.name.trim(),
        input.description.trim(),
        input.icon.as_deref(),
        input.visible_to.as_deref() as Option<&[String]>,
        input.position,
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "slug_taken"))?;
    audit_category(&mut tx, &state, account, ip, "created", category.id).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(category)))
}

/// Changes a category. A new limit or parent applies to its discussions
/// and its subcategories' discussions at once.
#[utoipa::path(
    put, path = "/admin/discussions/categories/{id}", tag = "discussions", operation_id = "updateDiscussionCategory", extensions(("x-una-permission" = json!(["studio.content", "discussions.manage_categories"]))),
    params(("id" = Id, Path)), request_body = CategoryInput,
    responses((status = 200, body = Category), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn update_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(input): Valid<CategoryInput>,
) -> ApiResult<Json<Category>> {
    let (mut tx, account) = admin_tx(&state, &viewer).await?;
    let tree = Tree::load(&mut tx).await?;
    if tree.get(id).is_none() {
        return Err(Error::not_found("category").into());
    }
    check_parent(&tree, Some(id), input.parent_id)?;
    let category = sqlx::query_as!(
        Category,
        r#"UPDATE discussion_categories
           SET parent_id = $2, slug = $3::text, name = $4, description = $5, icon = $6, visible_to = $7, position = $8
           WHERE id = $1
           RETURNING id AS "id: Id", parent_id AS "parent_id: Id", slug::text AS "slug!", name,
                     description, icon, visible_to, position"#,
        id.get(),
        input.parent_id.map(Id::get),
        input.slug,
        input.name.trim(),
        input.description.trim(),
        input.icon.as_deref(),
        input.visible_to.as_deref() as Option<&[String]>,
        input.position,
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "slug_taken"))?;
    let tree = Tree::load(&mut tx).await?;
    let changed = limited_otherwise(&mut tx, &tree, id).await?;
    una_content::hold_all(&mut tx, &changed).await?;
    apply_limits(&mut tx, &tree, id).await?;
    audit_category(&mut tx, &state, account, ip, "updated", id).await?;
    tx.commit().await?;
    Ok(Json(category))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DeleteQuery {
    /// Where its discussions go. Required when it has any, so deleting a
    /// limited category never opens its discussions to everyone.
    pub move_to: Option<Id>,
}

#[utoipa::path(
    delete, path = "/admin/discussions/categories/{id}", tag = "discussions", operation_id = "deleteDiscussionCategory", extensions(("x-una-permission" = json!(["studio.content", "discussions.manage_categories"]))),
    params(("id" = Id, Path), DeleteQuery),
    responses(
        (status = 204),
        (status = 409, description = "`has_subcategories` or `category_not_empty`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Query(query): Query<DeleteQuery>,
) -> ApiResult<StatusCode> {
    let (mut tx, account) = admin_tx(&state, &viewer).await?;
    let tree = Tree::load(&mut tx).await?;
    if tree.get(id).is_none() {
        return Ok(StatusCode::NO_CONTENT);
    }
    if tree.subtree(id).len() > 1 {
        return Err(Error::conflict("has_subcategories").into());
    }
    match query.move_to {
        Some(target) if target == id || tree.get(target).is_none() => {
            return Err(
                Error::invalid("move_to", "invalid_category", "Choose another category.").into(),
            );
        }
        Some(target) => {
            // Their shared rows before their own, as an edit takes them.
            let mut changed = limited_otherwise(&mut tx, &tree, target).await?;
            changed.extend(
                sqlx::query_scalar!(
                    "SELECT id FROM discussions WHERE category_id = $1",
                    id.get()
                )
                .fetch_all(&mut *tx)
                .await?,
            );
            una_content::hold_all(&mut tx, &changed).await?;
            sqlx::query!(
                "UPDATE discussions SET category_id = $2 WHERE category_id = $1",
                id.get(),
                target.get()
            )
            .execute(&mut *tx)
            .await?;
            apply_limits(&mut tx, &tree, target).await?;
        }
        None => {
            let used = sqlx::query_scalar!(
                r#"SELECT EXISTS (
                       SELECT 1 FROM discussions d JOIN content c ON c.id = d.id
                       WHERE d.category_id = $1 AND c.state <> 'deleted'
                   ) AS "e!""#,
                id.get()
            )
            .fetch_one(&mut *tx)
            .await?;
            if used {
                return Err(Error::conflict("category_not_empty").into());
            }
        }
    }
    sqlx::query!("DELETE FROM discussion_categories WHERE id = $1", id.get())
        .execute(&mut *tx)
        .await?;
    audit_category(&mut tx, &state, account, ip, "deleted", id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

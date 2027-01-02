//! una-rs's guardrails over what this site adds (`una_testkit::guardrails`):
//! the platform's own routes and tables are checked in una-rs, with its
//! budgets and exceptions.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde_json::json;
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use una_testkit::guardrails::{self, Budget, Guardrails};
use una_testkit::{Auth, TestApp};

/// The platform's migrations and the site's, as `migrate` applies them.
static MIGRATOR: LazyLock<Migrator> = LazyLock::new(|| una_testkit::migrator(&site::modules()));

/// The operations this site's modules add to una-rs's document.
fn checks() -> Guardrails {
    Guardrails::added(&site::modules(), &una_server::standard_modules())
}

/// Where the site's modules are written.
fn sources() -> Vec<PathBuf> {
    vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../modules")]
}

/// The query budget of each of the site's list routes: at most this many
/// queries a page, whatever its size. Lower one when a route gets cheaper.
fn budgets() -> Vec<Budget> {
    vec![Budget {
        operation: "listGreetings",
        path: "/api/v1/hello/greetings".into(),
        auth: Auth::None,
        warm: 1,
        cold: 1,
    }]
}

/// Data for every budgeted page to have at least 3 items.
async fn seed(app: &TestApp) {
    for name in ["ana", "bob", "cyd"] {
        let member = app.member(name).await;
        app.item_by(&member, "/api/v1/hello/greetings")
            .set("body", format!("Hi from {name}"))
            .create()
            .await;
    }
}

#[test]
fn the_site_adds_its_routes_and_problem_code() {
    let document = checks();
    let paths = document.document()["paths"].as_object().unwrap();
    assert!(paths.contains_key("/hello/greetings"));
    let codes = &document.document()["components"]["schemas"]["ProblemCode"]["enum"];
    assert!(
        codes
            .as_array()
            .unwrap()
            .contains(&json!(hello::LIMIT_REACHED))
    );
    assert!(MIGRATOR.iter().any(|m| m.description == "hello greetings"));
}

#[test]
fn every_list_route_has_a_budget() {
    checks().list_routes_have_budgets(budgets().iter().map(|b| b.operation));
}

#[test]
fn every_bare_array_route_is_a_known_short_list() {
    checks().bare_arrays_are_short_lists(&[]);
}

#[test]
fn deprecated_operations_have_dates_and_six_months_notice() {
    checks().deprecations_give_notice(&[]);
}

#[test]
fn problem_codes_are_listed() {
    checks().problem_codes_are_listed(&sources());
}

#[test]
fn documented_options_are_always_sent() {
    guardrails::options_are_always_sent(&sources());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn list_routes_cost_a_fixed_number_of_queries_with_caches(pool: PgPool) {
    let app = TestApp::with_modules(&pool, site::modules(), |_| {}).await;
    seed(&app).await;
    guardrails::budgets_hold(&app, &budgets(), true).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn list_routes_cost_a_fixed_number_of_queries_without_caches(pool: PgPool) {
    let app = TestApp::with_modules(&pool, site::modules(), |config| {
        config.cache.sessions_seconds = 0;
        config.cache.items_seconds = 0;
    })
    .await;
    seed(&app).await;
    guardrails::budgets_hold(&app, &budgets(), false).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn documented_security_matches_what_routes_require(pool: PgPool) {
    let app = TestApp::with_modules(&pool, site::modules(), |_| {}).await;
    checks().documented_security_holds(&app).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn kept_cards_have_the_triggers_that_keep_them_current(pool: PgPool) {
    let app = TestApp::with_modules(&pool, site::modules(), |_| {}).await;
    guardrails::kept_cards_have_triggers(&app).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn foreign_keys_to_deleted_rows_are_indexed(pool: PgPool) {
    guardrails::foreign_keys_are_indexed(&pool, &[]).await;
}

/// What this site's tables keep of a person, and how erasure treats it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_refers_to_a_person_says_how_it_is_erased(pool: PgPool) {
    let greetings = guardrails::Erasure::Kept("a greeting stays, as what else they wrote does");
    guardrails::erasure_is_declared(&pool, &[("hello_greetings.profile_id", greetings)]).await;
}

/// Which workspace a row of its tables is in.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_the_site_keeps_says_its_workspace(pool: PgPool) {
    let greetings = guardrails::Belongs::Profile("profile_id");
    guardrails::workspaces_are_declared(&pool, &[("hello_greetings", greetings)]).await;
}

/// And which part of a member's export has it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_the_site_holds_of_a_person_is_in_their_export(pool: PgPool) {
    let app = TestApp::with_modules(&pool, site::modules(), |_| {}).await;
    let greetings = guardrails::Exported::In("hello");
    guardrails::export_is_declared(&app, &[("hello_greetings.profile_id", greetings)]).await;
}

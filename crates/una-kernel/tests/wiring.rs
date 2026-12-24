//! What a process refuses to start with: an extension nothing registers,
//! and two routes that answer one request.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::{Request, StatusCode};
use sqlx::PgPool;
use una_kernel::http::Ext;
use una_kernel::{AppState, Manifest, Module, Registrar, Registry};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

/// What the `clock` module provides.
struct Clock(u32);

/// A module of the test's own making.
struct Part {
    name: &'static str,
    core: bool,
    depends_on: &'static [&'static str],
    register: fn(&mut Registrar<'_>),
}

impl Module for Part {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: self.name,
            version: "1",
            core: self.core,
            depends_on: self.depends_on,
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        (self.register)(r);
    }
}

fn clock(core: bool) -> Arc<dyn Module> {
    Arc::new(Part {
        name: "clock",
        core,
        depends_on: &[],
        register: |r| r.extension(|_: AppState| async { Ok(Clock(12)) }),
    })
}

fn between() -> Arc<dyn Module> {
    Arc::new(Part {
        name: "between",
        core: false,
        depends_on: &["clock"],
        register: |_| {},
    })
}

/// Reads `Clock`.
fn alarm(depends_on: &'static [&'static str]) -> Arc<dyn Module> {
    Arc::new(Part {
        name: "alarm",
        core: false,
        depends_on,
        register: |r| r.requires::<Clock>(),
    })
}

fn refusal(modules: &[Arc<dyn Module>]) -> String {
    Registry::build(modules)
        .err()
        .expect("the registry is refused")
        .to_string()
}

#[test]
fn a_required_extension_nothing_registers_is_refused_by_name() {
    let error = refusal(&[alarm(&[])]);
    assert!(
        error.contains("module `alarm` requires extension `wiring::Clock`, which no module"),
        "{error}"
    );
}

#[test]
fn an_optional_provider_must_be_among_the_dependencies() {
    let error = refusal(&[clock(false), alarm(&[])]);
    assert!(
        error.contains("`wiring::Clock` of the optional module `clock`"),
        "{error}"
    );
    assert!(Registry::build(&[clock(false), alarm(&["clock"])]).is_ok());
    // Through another module's dependency too.
    assert!(Registry::build(&[clock(false), between(), alarm(&["between"])]).is_ok());
    // No site is without a core module, so it needn't be named.
    assert!(Registry::build(&[clock(true), alarm(&[])]).is_ok());
}

#[test]
fn a_provider_is_listed_before_the_module_that_requires_it() {
    let error = refusal(&[alarm(&[]), clock(true)]);
    assert!(error.contains("must be listed after `clock`"), "{error}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn ext_extracts_what_a_module_registered(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![clock(true)]).await;
    let (mut parts, ()) = Request::new(()).into_parts();

    let Ext(clock) = Ext::<Clock>::from_request_parts(&mut parts, kernel.state())
        .await
        .unwrap();
    assert_eq!(clock.0, 12);

    // A read nobody declared answers a problem rather than panicking.
    let refused = Ext::<String>::from_request_parts(&mut parts, kernel.state())
        .await
        .unwrap_err();
    assert_eq!(refused.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(refused.code(), "internal");
}

#[utoipa::path(get, path = "/things/{id}", operation_id = "getThing", tag = "t", params(("id" = String, Path)), responses((status = 200)))]
async fn get_thing() {}

#[utoipa::path(delete, path = "/things/{id}", operation_id = "deleteThing", tag = "t", params(("id" = String, Path)), responses((status = 200)))]
async fn delete_thing() {}

#[utoipa::path(get, path = "/things/{id}", operation_id = "readThing", tag = "t", params(("id" = String, Path)), responses((status = 200)))]
async fn read_thing() {}

#[utoipa::path(put, path = "/things/{slug}", operation_id = "putThing", tag = "t", params(("slug" = String, Path)), responses((status = 200)))]
async fn put_thing() {}

#[utoipa::path(get, path = "/things/recent", operation_id = "recentThings", tag = "t", responses((status = 200)))]
async fn recent_things() {}

fn routed(name: &'static str, register: fn(&mut Registrar<'_>)) -> Arc<dyn Module> {
    Arc::new(Part {
        name,
        core: false,
        depends_on: &[],
        register,
    })
}

fn things() -> Arc<dyn Module> {
    routed("things", |r| {
        r.routes(OpenApiRouter::new().routes(routes!(get_thing)));
    })
}

#[test]
fn two_modules_cant_answer_one_method_and_path() {
    let copy = routed("copy", |r| {
        r.routes(OpenApiRouter::new().routes(routes!(read_thing)));
    });
    let error = refusal(&[things(), copy]);
    assert!(
        error.contains("route GET /things/{id} of module `copy` is already module `things`'s"),
        "{error}"
    );
}

#[test]
fn one_path_cant_name_its_parameters_two_ways() {
    let slugs = routed("slugs", |r| {
        r.routes(OpenApiRouter::new().routes(routes!(put_thing)));
    });
    let error = refusal(&[things(), slugs]);
    assert!(
        error.contains("route /things/{slug} of module `slugs` is /things/{id} of module `things`"),
        "{error}"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn routes_that_only_look_alike_are_served(pool: PgPool) {
    // Another method of the path, and a literal segment beside a parameter,
    // which the router prefers.
    let more = routed("more", |r| {
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(delete_thing))
                .routes(routes!(recent_things)),
        );
    });
    let mut kernel = common::kernel(&pool, vec![things(), more]).await;
    let routes = kernel.take_routes();
    let paths = &routes.get_openapi().paths.paths;
    assert!(paths["/things/{id}"].get.is_some());
    assert!(paths["/things/{id}"].delete.is_some());
    assert!(paths["/things/recent"].get.is_some());
}

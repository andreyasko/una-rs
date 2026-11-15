//! Schema names of the API document, across modules that don't know of
//! each other.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use una_kernel::http::Json;
use una_kernel::{Manifest, Module, Registrar, Registry};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

mod concerts {
    use serde::Serialize;
    use una_kernel::http::Json;
    use utoipa::ToSchema;

    #[derive(Serialize, ToSchema)]
    pub struct Event {
        pub title: String,
    }

    #[utoipa::path(get, path = "/concerts", operation_id = "concert", tag = "concerts",
        responses((status = 200, body = Event)))]
    pub async fn concert() -> Json<Event> {
        Json(Event {
            title: "Encore".into(),
        })
    }
}

mod bookings {
    use serde::Serialize;
    use una_kernel::http::Json;
    use utoipa::ToSchema;

    /// Another vendor's type of the same name and another shape.
    #[derive(Serialize, ToSchema)]
    pub struct Event {
        pub starts_at: i64,
    }

    #[utoipa::path(get, path = "/bookings", operation_id = "booking", tag = "bookings",
        responses((status = 200, body = Event)))]
    pub async fn booking() -> Json<Event> {
        Json(Event { starts_at: 0 })
    }
}

/// Answers with `concerts`' own type, as a module that depends on it would.
#[utoipa::path(get, path = "/tickets", operation_id = "ticket", tag = "tickets",
    responses((status = 200, body = concerts::Event)))]
async fn ticket() -> Json<concerts::Event> {
    Json(concerts::Event {
        title: "Encore".into(),
    })
}

struct Routes {
    name: &'static str,
    routes: fn() -> OpenApiRouter<una_kernel::AppState>,
}

impl Module for Routes {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: self.name,
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.routes((self.routes)());
    }
}

fn concerts() -> Arc<dyn Module> {
    Arc::new(Routes {
        name: "concerts",
        routes: || OpenApiRouter::new().routes(routes!(concerts::concert)),
    })
}

fn bookings() -> Arc<dyn Module> {
    Arc::new(Routes {
        name: "bookings",
        routes: || OpenApiRouter::new().routes(routes!(bookings::booking)),
    })
}

fn tickets() -> Arc<dyn Module> {
    Arc::new(Routes {
        name: "tickets",
        routes: || OpenApiRouter::new().routes(routes!(ticket)),
    })
}

#[test]
fn two_types_of_one_schema_name_are_refused_naming_both_modules() {
    let error = Registry::build(&[concerts(), bookings()])
        .err()
        .expect("the document would describe one module's routes with the other's type")
        .to_string();
    assert!(
        error.contains("schema `Event` of module `bookings` is not the one module `concerts`"),
        "{error}"
    );
}

#[test]
fn modules_may_document_the_same_type() {
    let registry = Registry::build(&[concerts(), tickets()]).unwrap();
    let doc = registry.into_routes().into_openapi();
    assert!(doc.components.unwrap().schemas.contains_key("Event"));
}

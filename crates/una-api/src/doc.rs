use una_core::FieldError;
use una_kernel::http::Problem;
use utoipa::OpenApi;

/// Document-level metadata; paths come from the modules.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "UNA API",
        description = "REST API of the UNA community platform. Lists use cursor pagination: \
                       pass `next_cursor` back as `cursor`. Errors are RFC 9457 problem documents \
                       with a stable `code`.",
        license(name = "MIT"),
    ),
    tags((name = "system", description = "Server information and message catalogs.")),
    components(schemas(Problem, FieldError)),
)]
pub struct ApiDoc;

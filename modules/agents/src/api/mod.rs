//! The agents API: providers and tools, agents and their runs, and chats.

mod agents;
mod chat;
mod oversight;
mod providers;

use una_kernel::AppState;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            providers::list_providers,
            providers::create_provider
        ))
        .routes(routes!(
            providers::update_provider,
            providers::delete_provider
        ))
        .routes(routes!(providers::list_tools))
        .routes(routes!(agents::list_agents, agents::create_agent))
        .routes(routes!(agents::update_agent, agents::delete_agent))
        .routes(routes!(agents::webhook_key))
        .routes(routes!(agents::run_now))
        .routes(routes!(agents::agent_runs))
        .routes(routes!(chat::chat_agents))
        .routes(routes!(chat::chat_agent))
        .routes(routes!(chat::my_threads))
        .routes(routes!(chat::my_thread))
        .routes(routes!(chat::chat))
        .routes(routes!(chat::webhook))
        .merge(oversight::routes())
}

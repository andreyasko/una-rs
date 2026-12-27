//! AI agents, as UNA's: an agent has a model provider (Claude, or any
//! server that speaks OpenAI's chat completions), instructions, the tools
//! it may use and what sets it off: people chatting with it, an event on
//! the site, a schedule, or a webhook. Each agent is its own profile and
//! acts through the site's API with that profile's session, so it can do
//! what its profile may and no more. Provider keys are stored sealed.

use std::collections::HashSet;
use std::sync::Arc;

use arc_swap::ArcSwap;
use serde::{Deserialize, Serialize};
use una_core::{FieldError, Id};
use una_identity::events::AccountDeleted;
use una_kernel::{
    AnyEvent, AppState, BlockSpec, Enqueue, Envelope, ItemParams, Job, Manifest, Module,
    PermissionSpec, Quota, Registrar, SettingsGroup, roles,
};
use utoipa::ToSchema;

mod api;
mod erase;
mod export;
pub mod governance;
mod provider;
mod run;
pub mod tools;

pub use governance::{AgentApprovalStatus, AgentRuleMode, CompiledRule, compile_rule};
pub use provider::ProviderKind;
pub use run::Trigger;
pub use tools::{Approver, ToolHandler, ToolInvocation, ToolRegistry, ToolSeverity, ToolSpec};

pub mod permissions {
    pub const CHAT: &str = "agents.chat";
    /// Chat with every chat agent, whichever roles it is offered to.
    pub const CHAT_ANY: &str = "agents.chat_any";
}

const CHANGE_TOPIC: &str = "agents";

pub struct AgentsModule;

impl Module for AgentsModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "agents",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["identity", "admin"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_identity::export::ExportSources>();
        r.settings::<AgentsSettings>();
        r.config::<AgentsConfig>("agents");
        r.permission(PermissionSpec {
            key: permissions::CHAT,
            description: "Chat with the site's agents.",
            granted_to: roles::MEMBERS,
            quota: Some(Quota {
                count: 60,
                period_secs: 3600,
            }),
            sensitive: false,
        });
        r.permission(PermissionSpec {
            key: permissions::CHAT_ANY,
            description: "Chat with every agent, whichever roles it is offered to.",
            granted_to: roles::ADMIN_ONLY,
            quota: None,
            sensitive: false,
        });
        r.extension(|_state: AppState| async move { Ok(Http(Http::builder().build()?)) });
        r.extension(|_state: AppState| async move { Ok(ToolRegistry::with_builtins()) });
        r.extension(|state: AppState| async move {
            if let Some(topics) = state.try_ext::<una_realtime::Topics>() {
                let admins: una_realtime::Authorize =
                    Arc::new(|state: AppState, viewer: una_identity::Viewer| {
                        Box::pin(async move {
                            una_admin::require_admin(
                                &state,
                                &viewer,
                                una_admin::permissions::CONFIGURATION,
                            )
                            .await
                            .map(|_| ())
                        })
                    });
                topics.install("queue.agent_runs", admins);
            }
            let listeners = EventAgents::default();
            listeners.reload(&state).await?;
            Ok(listeners)
        });
        r.on_change(CHANGE_TOPIC, |state: AppState| async move {
            state.ext::<EventAgents>().reload(&state).await
        });
        r.on_any(
            "event_agents",
            |state: &AppState, event_type: &str| {
                state.modules().is_enabled("agents") && state.ext::<EventAgents>().wants(event_type)
            },
            on_event,
        );
        r.job::<erase::EraseAccount>();
        r.on(
            "forget_account",
            |state: AppState, e: Envelope<AccountDeleted>| async move {
                erase::queue(&state, e.event.account_id).await?;
                Ok(())
            },
        );
        r.job::<RunAgent>();
        r.job::<Tick>();
        r.cron("agents.tick", "0 * * * * *", Tick);
        r.job::<SettleApprovals>();
        r.cron("agents.settle_approvals", "30 */5 * * * *", SettleApprovals);
        r.block(BlockSpec::new::<ItemParams>(
            "agents.chat",
            "A chat with one agent, for the people it's open to.",
            "/agents/{id}",
            false,
        ));
        r.install(|state: AppState| async move {
            if let Some(config) = state.try_ext::<una_kernel::ClientConfigInfo>() {
                config.fill(|state, features| {
                    features.member_agents_enabled = state.modules().is_enabled("agents")
                        && governance::ensure_not_stopped(state).is_ok();
                });
            }
            state
                .ext::<una_identity::export::ExportSources>()
                .install(Arc::new(export::AgentsExport))
        });
        r.routes(api::routes());
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

/// The `[agents]` configuration section.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AgentsConfig {
    /// Let providers' base URLs name this machine or a private network, for
    /// a model server run beside the site. Off, an address an admin types is
    /// held to the public internet, like any URL the server is asked to call.
    pub(crate) allow_private_networks: bool,
}

/// The HTTP client agents call providers with.
pub(crate) struct Http(pub(crate) reqwest::Client);

impl Http {
    fn builder() -> reqwest::ClientBuilder {
        Self::configure(reqwest::Client::builder())
    }

    /// What every client agents call providers with has.
    fn configure(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
        builder
            .connect_timeout(std::time::Duration::from_secs(10))
            .user_agent("una-agents")
    }

    /// The client for a provider. One with its own base URL gets a client
    /// tied to the addresses that URL resolved to, all public unless the
    /// configuration allows private networks, and follows no redirects.
    pub(crate) async fn for_provider(
        &self,
        state: &AppState,
        base_url: Option<&str>,
    ) -> anyhow::Result<reqwest::Client> {
        let Some(base_url) = base_url else {
            return Ok(self.0.clone());
        };
        let config: AgentsConfig = state.config().section("agents")?;
        self.for_base_url(base_url, config.allow_private_networks)
            .await
    }

    /// The client for a provider's own `base_url`. With private networks
    /// allowed it is the shared client; otherwise it is pinned
    /// (`una_kernel::outbound::pinned_builder`), which also means it
    /// takes no proxy from `HTTP(S)_PROXY` (a proxy connects where it
    /// likes) and refuses a URL with credentials in it.
    async fn for_base_url(
        &self,
        base_url: &str,
        allow_private_networks: bool,
    ) -> anyhow::Result<reqwest::Client> {
        if allow_private_networks {
            return Ok(self.0.clone());
        }
        let url = reqwest::Url::parse(base_url)?;
        // No overall timeout: a model's answer streams for as long as it takes.
        Ok(Self::configure(una_kernel::outbound::pinned_builder(&url, false).await?).build()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_base_url_on_this_machine_is_refused_unless_allowed() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let http = Http(Http::builder().build().unwrap());
        let refused = http.for_base_url(&base_url, false).await.unwrap_err();
        assert!(refused.to_string().contains("public"), "{refused:#}");
        for refused in [
            "http://localhost:1/v1",
            "http://user:pw@example.com/v1",
            "ftp://example.com/",
        ] {
            assert!(
                http.for_base_url(refused, false).await.is_err(),
                "{refused}"
            );
        }
        http.for_base_url(&base_url, true).await.unwrap();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct AgentsSettings {
    /// Runs an event or webhook can start for one agent in an hour; more
    /// are dropped, so an agent set off by what it posts can't loop.
    pub runs_per_hour: u32,
    /// Global Emergency Stop halting all active, queued, and new agent runs.
    pub emergency_stop: bool,
    /// Site-wide daily token budget pre-reserved before each model step.
    pub daily_token_budget: u32,
    /// Daily ceiling on high- and critical-severity tool executions.
    pub daily_high_severity_limit: u32,
    /// Pause high- and critical-severity tool calls for digest-bound operator approval.
    pub require_approval_for_high: bool,
}

impl Default for AgentsSettings {
    fn default() -> Self {
        Self {
            runs_per_hour: 30,
            emergency_stop: false,
            daily_token_budget: 500_000,
            daily_high_severity_limit: 25,
            require_approval_for_high: true,
        }
    }
}

impl SettingsGroup for AgentsSettings {
    const KEY: &'static str = "agents";

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if !(1..=10_000).contains(&self.runs_per_hour) {
            errors.push(FieldError::new(
                "runs_per_hour",
                "out_of_range",
                "Must be 1 to 10000.",
            ));
        }
        if !(1_000..=100_000_000).contains(&self.daily_token_budget) {
            errors.push(FieldError::new(
                "daily_token_budget",
                "out_of_range",
                "Must be 1000 to 100000000.",
            ));
        }
        if self.daily_high_severity_limit > 10_000 {
            errors.push(FieldError::new(
                "daily_high_severity_limit",
                "out_of_range",
                "Must be 0 to 10000.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// Event types active event agents listen for, so the dispatcher only
/// queues work for events someone wants.
#[derive(Default)]
pub(crate) struct EventAgents(ArcSwap<HashSet<String>>);

impl EventAgents {
    pub(crate) async fn reload(&self, state: &AppState) -> anyhow::Result<()> {
        let types = sqlx::query_scalar!(
            r#"SELECT DISTINCT event_type AS "event_type!" FROM agents
               WHERE active AND trigger = 'event' AND event_type IS NOT NULL"#
        )
        .fetch_all(state.db().rw())
        .await?;
        self.0.store(Arc::new(types.into_iter().collect()));
        Ok(())
    }

    /// Whether an agent listens for `event_type`, or for one kind of it
    /// (`content.item_published.post`).
    fn wants(&self, event_type: &str) -> bool {
        let listened = self.0.load();
        listened.contains(event_type)
            || listened.iter().any(|l| {
                l.strip_prefix(event_type)
                    .is_some_and(|rest| rest.starts_with('.'))
            })
    }
}

/// Tells every node that agents changed (their events, mostly).
pub(crate) async fn announce(conn: &mut sqlx::PgConnection) -> anyhow::Result<()> {
    una_kernel::notify(conn, CHANGE_TOPIC).await?;
    Ok(())
}

/// Ids in an event that name who did it; an agent never reacts to itself.
const ACTOR_FIELDS: [&str; 4] = ["actor_id", "author_id", "profile_id", "by_id"];

async fn on_event(state: AppState, event: AnyEvent) -> anyhow::Result<()> {
    if state.settings().get::<AgentsSettings>().emergency_stop {
        return Ok(());
    }
    // An agent may name the event, or the event and the kind of item it is about.
    let of_kind = event.event["kind"]
        .as_str()
        .filter(|kind| !kind.is_empty())
        .map(|kind| format!("{}.{kind}", event.event_type));
    let agents = sqlx::query!(
        r#"SELECT id AS "id: Id", profile_id AS "profile_id: Id" FROM agents
           WHERE active AND trigger = 'event' AND (event_type = $1 OR event_type = $2)"#,
        event.event_type,
        of_kind,
    )
    .fetch_all(state.db().rw())
    .await?;
    let mut tx = state.db().rw().begin().await?;
    for agent in agents {
        let by_itself = ACTOR_FIELDS.iter().any(|f| {
            let value = &event.event[f];
            value
                .as_str()
                .map(str::to_owned)
                .or_else(|| value.as_i64().map(|n| n.to_string()))
                == Some(agent.profile_id.to_string())
        });
        if by_itself {
            continue;
        }
        let input = format!(
            "Something happened on the site: `{}`.\n\n```json\n{}\n```",
            event.event_type,
            serde_json::to_string_pretty(&event.event)?
        );
        Enqueue::new(&RunAgent {
            agent_id: agent.id,
            trigger: Trigger::Event,
            input,
        })?
        .unique_key(format!("agents.run:{}:{}", agent.id, event.id))
        .send(&mut tx, state.ids())
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Runs an agent that isn't a chat: an event, a schedule or a webhook set it off.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RunAgent {
    pub(crate) agent_id: Id,
    pub(crate) trigger: Trigger,
    pub(crate) input: String,
}

impl Job for RunAgent {
    const KIND: &'static str = "agents.run";
    // A model call that failed is not retried blindly: it costs money.
    const MAX_ATTEMPTS: i32 = 2;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        if state.settings().get::<AgentsSettings>().emergency_stop {
            tracing::warn!(agent = %self.agent_id, "agent run skipped: global emergency stop active");
            return Ok(());
        }
        let Some(agent) = run::load(&state, self.agent_id).await? else {
            return Ok(());
        };
        let limit = i64::from(state.settings().get::<AgentsSettings>().runs_per_hour);
        let recent = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM agent_runs
               WHERE agent_id = $1 AND trigger <> 'chat' AND started_at > now() - interval '1 hour'"#,
            agent.id.get(),
        )
        .fetch_one(state.db().rw())
        .await?;
        if recent >= limit {
            tracing::warn!(agent = %agent.id, "agent run dropped: hourly limit reached");
            return Ok(());
        }
        let thread = run::new_thread(&state, agent.id, None).await?;
        run::run(&state, &agent, thread, self.trigger, &self.input, None).await?;
        Ok(())
    }
}

/// Starts schedule agents whose time has come, every minute.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Tick;

impl Job for Tick {
    const KIND: &'static str = "agents.tick";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        if !state.modules().is_enabled("agents")
            || state.settings().get::<AgentsSettings>().emergency_stop
        {
            return Ok(());
        }
        let agents = sqlx::query!(
            r#"SELECT id AS "id: Id", schedule AS "schedule!", coalesce(last_run_at, created_at) AS "since!"
               FROM agents WHERE active AND trigger = 'schedule' AND schedule IS NOT NULL"#
        )
        .fetch_all(state.db().rw())
        .await?;
        let now = state.clock().database_now();
        let mut tx = state.db().rw().begin().await?;
        for agent in agents {
            let Ok(schedule) = agent.schedule.parse::<cron::Schedule>() else {
                continue;
            };
            let Some(due) = schedule.after(&agent.since).next().filter(|t| *t <= now) else {
                continue;
            };
            Enqueue::new(&RunAgent {
                agent_id: agent.id,
                trigger: Trigger::Schedule,
                input: format!(
                    "It's {}. Do your scheduled task.",
                    due.format("%Y-%m-%d %H:%M UTC")
                ),
            })?
            .unique_key(format!("agents.scheduled:{}:{}", agent.id, due.timestamp()))
            .send(&mut tx, state.ids())
            .await?;
            // Counted from here, so a run that's dropped isn't queued again.
            sqlx::query!(
                "UPDATE agents SET last_run_at = $2 WHERE id = $1",
                agent.id.get(),
                due
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Ends approvals whose process died while their tool ran. Whether the tool
/// took effect isn't known, so it isn't run again: the run says so, for
/// someone to look.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct SettleApprovals;

/// Far past what an API call takes. A tool that's slower still records its
/// result over this one when it ends.
const ABANDONED_AFTER_SECS: f64 = 15.0 * 60.0;

impl Job for SettleApprovals {
    const KIND: &'static str = "agents.settle_approvals";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let settled = sqlx::query!(
            "WITH abandoned AS (
                 UPDATE agent_approvals SET status = 'approved'
                 WHERE status = 'running' AND decided_at < now() - make_interval(secs => $1)
                 RETURNING run_id
             )
             UPDATE agent_runs r SET status = 'failed', finished_at = now(),
                    error = 'The server stopped while the approved tool ran. Check whether it took effect before trying again.'
             FROM abandoned WHERE r.id = abandoned.run_id",
            ABANDONED_AFTER_SECS,
        )
        .execute(state.db().rw())
        .await?
        .rows_affected();
        if settled > 0 {
            tracing::warn!(
                settled,
                "approved agent tools ended with no result recorded"
            );
        }
        Ok(())
    }
}

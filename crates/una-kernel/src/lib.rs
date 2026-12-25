//! The una-rs kernel: what every module builds on.
//!
//! - [`module`]: compile-time modules, enabled per site at runtime.
//! - [`config`]: layered process configuration.
//! - [`events`]: typed domain events through a transactional outbox.
//! - [`jobs`] and [`cron`]: durable background work on Postgres.
//! - [`settings`]: typed, validated, hot-reloaded site settings.
//! - [`i18n`]: message catalogs.
//! - [`http`]: problem-details errors and extractors for module handlers.
//! - [`layout`]: block and form types for server-driven pages.
//! - [`digest`]: what stored digests are made with.
//! - [`profile_type`]: types of profile and where their pages are.
//! - [`telemetry`] and [`trace`]: logs, metrics and OpenTelemetry spans.

mod builtin;
pub mod cache;
pub mod config;
pub mod cron;
pub mod digest;
mod discovery;
pub mod events;
mod extension;
pub mod http;
pub mod i18n;
mod idempotency;
pub mod jobs;
mod jobs_ops;
pub mod jose;
mod kernel;
pub mod layout;
mod listener;
pub mod module;
pub mod node;
pub mod notification;
pub mod outbound;
pub mod payload;
pub mod permission;
pub mod profile_type;
mod query;
pub mod rate;
pub mod settings;
mod state;
pub mod telemetry;
pub mod trace;
pub mod workflow;
mod workflow_ops;

pub use builtin::{KernelSettings, SiteSettings};
pub use cache::IdCache;
pub use config::{
    CacheConfig, Config, EntriesSpec, Environment, MAX_LOST_WRITE_MARGIN_MS, SectionSpec,
};
pub use discovery::{
    ClientConfigInfo, ClientFeatures, ClientTypeInfo, ClientTypesInfo, PushInfo, PushService,
    RealtimeInfo, RealtimeLimits, SignIn, SignInInfo, SignInProvider, SignInProviderKind,
};
pub use events::{AnyEvent, DomainEvent, Envelope, publish};
pub use extension::{notify, notify_detail};
pub use idempotency::{ActsAsNow, KeyOwner, SessionCheck};
pub use jobs::{Enqueue, Job, JobStatus};
pub use kernel::{Kernel, KernelOptions, Roles};
pub use layout::{
    AudienceHint, BlockSpec, Facet, FieldCondition, FieldEntry, FieldHint, FieldLink,
    FormAdditions, FormChoice, FormExtension, FormMethod, FormNotice, FormRequest, FormSpec,
    ItemListParams, ItemParams, ListParams, NoParams, NoticeLink, Widget,
};
pub use module::{Manifest, Module, Modules, Registrar, Registry, migrator};
pub use node::IdSource;
pub use notification::{Channel, NotificationGroup, NotificationSpec};
pub use payload::{NoData, PayloadSpec};
pub use permission::{PermissionSpec, Quota, STUDIO_PREFIX, is_studio, roles};
pub use profile_type::{ProfilePath, ProfileType, ProfileTypes};
pub use settings::{Settings, SettingsGroup, SettingsGroupInfo, WrittenSettings};
pub use state::AppState;
pub use workflow::{
    ApprovalOutcome, StartWorkflow, WaitOutcome, Workflow, WorkflowContext, WorkflowError,
    WorkflowResult, WorkflowStatus, WorkflowStepStatus,
};

/// Re-exported so modules use the same versions as the kernel.
pub use {axum, utoipa, utoipa_axum};

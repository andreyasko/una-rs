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
    tags(
        (name = "system", description = "Server information and message catalogs."),
        (name = "auth", description = "Registration, sign-in, two-factor, email verification and password reset. \
                                        Browsers get an HttpOnly session cookie and must send `X-CSRF-Token` on unsafe requests; \
                                        other clients send `Authorization: Bearer <token>`."),
        (name = "account", description = "The signed-in account: profiles, sessions, password and two-factor setup."),
        (name = "profiles", description = "Person and organization profiles."),
        (name = "graph", description = "Follows, friendships, blocks and mutes."),
        (name = "social", description = "Comments, reactions, votes, favorites, views, reports, tags, polls and link previews on any content."),
        (name = "moderation", description = "Reports and items waiting for review, for moderators."),
        (name = "media", description = "Uploads and signed file URLs."),
        (name = "notifications", description = "In-app notifications."),
        (name = "realtime", description = "WebSocket push of the acting profile's events."),
        (name = "search", description = "Full-text search and profile lookup."),
        (name = "admin", description = "Settings, modules, permissions and the audit log, for Studio."),
        (name = "types", description = "Zero-DDL runtime content types, versioned manifests, and slotted item CRUD."),
        (name = "posts", description = "Posts with drafts, scheduling, revisions and categories."),
        (name = "groups", description = "Groups, membership, roles, invitations and group content."),
        (name = "discussions", description = "Forum threads: categories, replies, pinning, locking, resolving, subscriptions and unread tracking."),
        (name = "timeline", description = "Feed posts, reposts, and the home, public, hot, For You and profile feeds."),
        (name = "invites", description = "Invitations to join, invite-only sign-up and requests for an invitation."),
        (name = "workspaces", description = "Workspaces people make on one site: their members, roles, invitations and usage."),
        (name = "contact", description = "The contact form: messages to the site."),
        (name = "layout", description = "Server-driven pages and menus, form schemas, and their editing for Studio."),
        (name = "agents", description = "AI agents: providers, tools, runs and chat threads."),
        (name = "albums", description = "Albums of photos, videos and files."),
        (name = "events", description = "Events with dates, places and attendance."),
        (name = "files", description = "Shared files."),
        (name = "messages", description = "Direct and group conversations."),
        (name = "threads", description = "Channels in a group, threads and replies at any depth, their revisions and following."),
        (name = "payments", description = "What the site sells, checkout through the payment provider, and orders."),
        (name = "photos", description = "Photos."),
        (name = "videos", description = "Videos, uploaded or embedded."),
    ),
    components(schemas(Problem, FieldError)),
)]
pub struct ApiDoc;

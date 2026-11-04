-- AI agents, as UNA's: an agent has a model provider, instructions, the
-- tools it may use and what sets it off (a chat, an event, a schedule or a
-- webhook). Each acts as its own profile through the site's API.

CREATE TYPE agent_provider_kind AS ENUM ('anthropic', 'openai');

CREATE TABLE agent_providers (
    id         bigint PRIMARY KEY,
    name       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    kind       agent_provider_kind NOT NULL,
    -- For OpenAI-compatible servers (Ollama, Mistral...); NULL: the provider's own.
    base_url   text CHECK (base_url ~ '^https?://'),
    model      text NOT NULL CHECK (char_length(model) BETWEEN 1 AND 100),
    -- Sealed with the server secret; never sent to clients.
    api_key    bytea,
    -- `low` to `max`, where the provider has it.
    effort     text CHECK (effort IN ('low', 'medium', 'high', 'xhigh', 'max')),
    max_tokens integer NOT NULL DEFAULT 16000 CHECK (max_tokens BETWEEN 256 AND 128000),
    active     boolean NOT NULL DEFAULT true,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TYPE agent_trigger AS ENUM ('chat', 'event', 'schedule', 'webhook');

CREATE TABLE agents (
    id               bigint PRIMARY KEY,
    name             text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    description      text NOT NULL DEFAULT '' CHECK (char_length(description) <= 1000),
    provider_id      bigint NOT NULL REFERENCES agent_providers (id),
    -- The profile it acts as, and the sealed token of its session.
    profile_id       bigint NOT NULL REFERENCES profiles (id),
    session_token    bytea NOT NULL,
    instructions     text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 20000),
    trigger          agent_trigger NOT NULL DEFAULT 'chat',
    -- `posts.published` and the like, for `event` agents.
    event_type       text CHECK (event_type ~ '^[a-z_]+\.[a-z_.]+$'),
    -- Six cron fields, seconds first, for `schedule` agents.
    schedule         text CHECK (char_length(schedule) <= 100),
    -- SHA-256 of the bearer key `webhook` agents are called with.
    webhook_key_hash bytea,
    tools            text[] NOT NULL DEFAULT '{}',
    -- Who may chat with it, by role.
    chat_roles       text[] NOT NULL DEFAULT '{member}',
    max_turns        integer NOT NULL DEFAULT 30 CHECK (max_turns BETWEEN 1 AND 500),
    max_input_chars  integer NOT NULL DEFAULT 4000 CHECK (max_input_chars BETWEEN 100 AND 100000),
    -- Tool rounds in one run, so a confused model stops.
    max_steps        integer NOT NULL DEFAULT 8 CHECK (max_steps BETWEEN 1 AND 50),
    active           boolean NOT NULL DEFAULT false,
    last_run_at      timestamptz,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    CHECK (trigger <> 'event' OR event_type IS NOT NULL),
    CHECK (trigger <> 'schedule' OR schedule IS NOT NULL)
);

CREATE INDEX agents_trigger ON agents (trigger) WHERE active;

-- A conversation with an agent: one person's, or one run's.
CREATE TABLE agent_threads (
    id         bigint PRIMARY KEY,
    agent_id   bigint NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    account_id bigint REFERENCES accounts (id) ON DELETE CASCADE,
    title      text NOT NULL DEFAULT '' CHECK (char_length(title) <= 200),
    turns      integer NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX agent_threads_owner ON agent_threads (agent_id, account_id, id DESC);

-- Turns in the provider's own shape, replayed unchanged.
CREATE TABLE agent_messages (
    id         bigint PRIMARY KEY,
    thread_id  bigint NOT NULL REFERENCES agent_threads (id) ON DELETE CASCADE,
    role       text NOT NULL CHECK (role IN ('user', 'assistant')),
    content    jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX agent_messages_thread ON agent_messages (thread_id, id);

CREATE TYPE agent_run_status AS ENUM ('running', 'done', 'failed');

-- What an agent did: for its activity log in Studio.
CREATE TABLE agent_runs (
    id            bigint PRIMARY KEY,
    agent_id      bigint NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    trigger       agent_trigger NOT NULL,
    thread_id     bigint REFERENCES agent_threads (id) ON DELETE SET NULL,
    status        agent_run_status NOT NULL DEFAULT 'running',
    input         text NOT NULL DEFAULT '',
    output        text NOT NULL DEFAULT '',
    tool_calls    jsonb NOT NULL DEFAULT '[]',
    error         text,
    input_tokens  integer NOT NULL DEFAULT 0,
    output_tokens integer NOT NULL DEFAULT 0,
    started_at    timestamptz NOT NULL DEFAULT now(),
    finished_at   timestamptz
);

CREATE INDEX agent_runs_agent ON agent_runs (agent_id, id DESC);

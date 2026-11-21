-- When a sign-in at a provider started, by the server's clock: a
-- confirmation holds the provider's `auth_time` to it, so the person must
-- have signed in there after it began (docs/sign-in-providers.md, O3).
ALTER TABLE external_flows ADD COLUMN started_at timestamptz NOT NULL DEFAULT now();

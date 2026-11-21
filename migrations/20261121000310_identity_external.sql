-- Sign-in through identity providers (docs/sign-in-providers.md, O3): the
-- people a provider names, linked to accounts, and the sign-ins under way.

-- A person at a provider, linked to an account here. `provider` is the id
-- `una.toml` gives it (`[sign_in.providers.<id>]`); `subject` the claim
-- that names the person there (`sub`; Microsoft's `oid`, unique only
-- within its tenant, so `tenant` holds the token's `tid`). Providers
-- without tenants leave it null, and a null is one tenant for uniqueness.
CREATE TABLE external_identities (
    id             bigint PRIMARY KEY,
    account_id     bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    provider       text NOT NULL CHECK (provider ~ '^[a-z0-9_]{1,32}$'),
    subject        text NOT NULL CHECK (char_length(subject) BETWEEN 1 AND 255),
    tenant         text CHECK (char_length(tenant) BETWEEN 1 AND 64),
    -- What the provider last said of the person's email.
    email          citext,
    email_verified boolean NOT NULL DEFAULT false,
    created_at     timestamptz NOT NULL DEFAULT now(),
    last_used_at   timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT external_identities_subject_key UNIQUE NULLS NOT DISTINCT (provider, subject, tenant)
);

CREATE INDEX external_identities_account ON external_identities (account_id);

-- Deleting an account keeps its row (it is marked deleted), so the cascade
-- doesn't run: its links go when it is marked, by whatever path marks it
-- (the API, the importer, SQL), and the provider's person no longer
-- reaches it.
CREATE FUNCTION external_identities_forget_deleted() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM external_identities WHERE account_id = NEW.id;
    RETURN NULL;
END;
$$;

CREATE TRIGGER accounts_deleted_forget_identities
    AFTER UPDATE OF status ON accounts
    FOR EACH ROW
    WHEN (NEW.status = 'deleted' AND OLD.status IS DISTINCT FROM 'deleted')
    EXECUTE FUNCTION external_identities_forget_deleted();

-- A sign-in at a provider under way, from `start` to its callback: short
-- lived and used once. The client keeps `flow`, a secret whose hash is
-- `binding_hash`, so a callback another browser was sent to (someone's
-- code and state) finds nothing. Only hashes of the state and of the
-- sign-up token are kept, and the PKCE verifier and the identity waiting
-- for a sign-up form are sealed with the server's key.
CREATE TABLE external_flows (
    id                bigint PRIMARY KEY,
    state_hash        bytea NOT NULL UNIQUE,
    binding_hash      bytea NOT NULL,
    provider          text NOT NULL,
    purpose           text NOT NULL CHECK (purpose IN ('sign_in', 'confirm')),
    client            session_kind NOT NULL,
    nonce             text NOT NULL,
    verifier_sealed   bytea NOT NULL,
    redirect_uri      text NOT NULL,
    -- A confirmation: the account and the session it confirms.
    account_id        bigint REFERENCES accounts (id) ON DELETE CASCADE,
    session_id        bigint REFERENCES sessions (id) ON DELETE CASCADE,
    invite            text,
    expires_at        timestamptz NOT NULL,
    used_at           timestamptz,
    -- A sign-up waiting for its form (`POST /auth/external/complete`).
    signup_hash       bytea UNIQUE,
    claims_sealed     bytea,
    signup_expires_at timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now(),
    CHECK ((purpose = 'confirm') = (account_id IS NOT NULL AND session_id IS NOT NULL))
);

CREATE INDEX external_flows_account ON external_flows (account_id) WHERE account_id IS NOT NULL;
CREATE INDEX external_flows_session ON external_flows (session_id) WHERE session_id IS NOT NULL;
CREATE INDEX external_flows_expiry ON external_flows (expires_at);

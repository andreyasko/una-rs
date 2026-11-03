-- Invitations to join, and requests for one when joining needs an invite.
CREATE TABLE invites (
    id                bigint PRIMARY KEY,
    -- NULL for invites the site sends (an approved request).
    inviter_id        bigint REFERENCES profiles (id) ON DELETE CASCADE,
    email             citext,
    token_hash        bytea NOT NULL UNIQUE,
    expires_at        timestamptz NOT NULL,
    seen_at           timestamptz,
    joined_at         timestamptz,
    joined_account_id bigint REFERENCES accounts (id) ON DELETE SET NULL,
    revoked_at        timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX invites_inviter ON invites (inviter_id, id DESC);

CREATE TYPE invite_request_status AS ENUM ('pending', 'approved', 'rejected');

CREATE TABLE invite_requests (
    id         bigint PRIMARY KEY,
    name       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    email      citext NOT NULL,
    note       text NOT NULL DEFAULT '' CHECK (char_length(note) <= 1000),
    status     invite_request_status NOT NULL DEFAULT 'pending',
    invite_id  bigint REFERENCES invites (id) ON DELETE SET NULL,
    handled_by bigint REFERENCES accounts (id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
-- One open request per address.
CREATE UNIQUE INDEX invite_requests_pending ON invite_requests (email) WHERE status = 'pending';
CREATE INDEX invite_requests_status ON invite_requests (status, id DESC);

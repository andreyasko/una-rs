-- Throwaway email domains, refreshed from a public list by a weekly job.
CREATE TABLE spam_email_domains (
    domain     text PRIMARY KEY CHECK (char_length(domain) <= 253),
    updated_at timestamptz NOT NULL DEFAULT now()
);

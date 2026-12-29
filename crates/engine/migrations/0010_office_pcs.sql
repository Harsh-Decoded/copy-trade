-- Part 10: the office PCs that an admin let in, and whether the main PC listens for them. The private key of the
-- certificate is not here but in the key store of the main PC, and of a PC's own secret only its SHA-256.

CREATE TABLE office_access (
    only_one    boolean     PRIMARY KEY DEFAULT true CHECK (only_one),
    -- Rule 1.
    is_on       boolean     NOT NULL DEFAULT false,
    -- Rule 2.
    port        integer     NOT NULL DEFAULT 47810 CHECK (port BETWEEN 1024 AND 65535),
    -- DER; NULL until it was switched on for the first time.
    certificate bytea CHECK (octet_length(certificate) > 0),
    version     bigint      NOT NULL DEFAULT 1,
    -- NULL until a person changes something.
    updated_at  timestamptz,
    updated_by  text REFERENCES app_user (user_id),
    CHECK (certificate IS NOT NULL OR NOT is_on)
);
INSERT INTO office_access DEFAULT VALUES;

CREATE TABLE office_pc (
    pc_id        bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Rule 13. The records of actions keep the name as text, so a removed PC keeps its row only for this list.
    name         text        NOT NULL CHECK (char_length(name) BETWEEN 2 AND 40),
    -- Rule 11: SHA-256 of the secret that this PC keeps.
    secret_hash  bytea       NOT NULL UNIQUE CHECK (octet_length(secret_hash) = 32),
    added_at     timestamptz NOT NULL,
    added_by     text        NOT NULL REFERENCES app_user (user_id),
    last_seen_at timestamptz NOT NULL,
    removed_at   timestamptz,
    removed_by   text REFERENCES app_user (user_id),
    CHECK ((removed_at IS NULL) = (removed_by IS NULL))
);
CREATE UNIQUE INDEX office_pc_name ON office_pc (lower(name)) WHERE removed_at IS NULL;

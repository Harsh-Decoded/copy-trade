-- Several masters, each with its own clients (decision 0035). A master of files reads one account code out of the trade
-- files; a master of the kind "account" is one account at the broker, read through its log in (part 8).

CREATE TYPE master_kind AS ENUM ('files', 'account');

CREATE TABLE master (
    master_id  bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name       text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 60),
    kind       master_kind NOT NULL,
    version    bigint      NOT NULL DEFAULT 1,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    updated_by text        NOT NULL REFERENCES app_user (user_id),
    -- A deleted master stays for the records; it reads nothing and has no clients.
    deleted_at timestamptz
);
CREATE UNIQUE INDEX master_name ON master (lower(name)) WHERE deleted_at IS NULL;

-- The files that were set up before there were several masters belong to the first one.
INSERT INTO master (name, kind, created_at, updated_at, updated_by)
SELECT 'Master 1', 'files', created_at, updated_at, updated_by FROM master_source ORDER BY created_at LIMIT 1;

ALTER TABLE master_source ADD COLUMN master_id bigint REFERENCES master (master_id);
UPDATE master_source SET master_id = (SELECT min(master_id) FROM master);
ALTER TABLE master_source ALTER COLUMN master_id SET NOT NULL, DROP CONSTRAINT master_source_pkey,
    ADD PRIMARY KEY (master_id, kind), ADD UNIQUE (count_no, kind);

-- A count number belongs to one master, so everything that was read under it does too.
CREATE SEQUENCE master_count_no;
SELECT setval('master_count_no', (SELECT coalesce(max(count_no), 0) + 1 FROM master_source));

ALTER TABLE master_trade ADD COLUMN master_id bigint REFERENCES master (master_id);
UPDATE master_trade SET master_id = (SELECT min(master_id) FROM master);
ALTER TABLE master_trade ALTER COLUMN master_id SET NOT NULL;

-- Which master a client follows, from when to when. A client follows one master at a time (Smit, 2026-12-28) and can be
-- put under another one later; a row of its own for each time keeps the earlier ones and leaves room for more than one.
CREATE TABLE client_master (
    link_id    bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    client_id  bigint      NOT NULL REFERENCES client_account (client_id) ON DELETE CASCADE,
    master_id  bigint      NOT NULL REFERENCES master (master_id),
    since      timestamptz NOT NULL,
    added_by   text        NOT NULL REFERENCES app_user (user_id),
    -- NULL while the client follows this master.
    until      timestamptz CHECK (until >= since),
    ended_by   text        REFERENCES app_user (user_id),
    CHECK ((until IS NULL) = (ended_by IS NULL))
);
CREATE UNIQUE INDEX client_master_now ON client_master (client_id) WHERE until IS NULL;
CREATE INDEX client_master_clients ON client_master (master_id) WHERE until IS NULL;
INSERT INTO client_master (client_id, master_id, since, added_by)
SELECT client_id, master_id, client_account.created_at, client_account.updated_by FROM client_account CROSS JOIN master;

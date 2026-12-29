-- Part 6: LIVE as a mode, the kill switch, what happens after a refused order, and whether a log in was seen to count
-- lots. What an order went through is in the tables of part 5 already. Times are UTC.

-- A new value cannot be used in the transaction that adds it, so nothing below names it.
ALTER TYPE app_mode ADD VALUE IF NOT EXISTS 'live';

-- The kill switch (rule 19): on while killed_at is set, also after a restart.
ALTER TABLE mirror_state
    ADD COLUMN killed_at    timestamptz,
    -- NULL when the app pressed it itself.
    ADD COLUMN killed_by    text REFERENCES app_user (user_id),
    ADD COLUMN killed_words text,
    ADD CHECK ((killed_at IS NULL) = (killed_words IS NULL)),
    ADD CHECK (killed_by IS NULL OR killed_at IS NOT NULL),
    ADD CHECK (killed_at IS NULL OR run = 'stopped');

-- What follows a refused order (rule 14).
CREATE TYPE after_refusal AS ENUM ('go_on', 'stop_client', 'stop_all');
ALTER TABLE mirror_rule ADD COLUMN after_refusal after_refusal NOT NULL DEFAULT 'go_on';

-- Who gets no new positions after a refused order, until a person allows it again. client_id is NULL for everyone.
CREATE TABLE refusal_stop (
    stop_id    bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    mode       app_mode    NOT NULL,
    client_id  bigint      REFERENCES client_account (client_id) ON DELETE CASCADE,
    words      text        NOT NULL,
    created_at timestamptz NOT NULL,
    ended_at   timestamptz,
    ended_by   text        REFERENCES app_user (user_id),
    CHECK ((ended_at IS NULL) = (ended_by IS NULL))
);
CREATE UNIQUE INDEX refusal_stop_now ON refusal_stop (mode, client_id) NULLS NOT DISTINCT WHERE ended_at IS NULL;

-- Since when it is seen that this server makes lots of the quantity of an order (rule 8). Another server starts again.
ALTER TABLE xts_log_in ADD COLUMN counts_lots_since timestamptz;

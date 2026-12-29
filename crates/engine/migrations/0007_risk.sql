-- Part 7: the largest loss and the largest profit of a client's day. Amounts are whole rupees without a sign; results
-- are rupees with a sign, before brokerage and taxes. Times are UTC; a day is an Indian day.

CREATE TYPE limit_side AS ENUM ('loss', 'profit');

-- What happens at a limit, for all clients (rule 27).
CREATE TABLE at_limit (
    only_one   boolean     PRIMARY KEY DEFAULT true CHECK (only_one),
    -- Also close what the app opened, without asking.
    closes     boolean     NOT NULL,
    version    bigint      NOT NULL,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    updated_by text        NOT NULL REFERENCES app_user (user_id)
);

-- A client without a row has no limits (rule 24).
CREATE TABLE day_limit (
    client_id      bigint      PRIMARY KEY REFERENCES client_account (client_id) ON DELETE CASCADE,
    is_on          boolean     NOT NULL,
    largest_loss   bigint CHECK (largest_loss > 0),
    largest_profit bigint CHECK (largest_profit > 0),
    version        bigint      NOT NULL,
    created_at     timestamptz NOT NULL,
    updated_at     timestamptz NOT NULL,
    updated_by     text        NOT NULL REFERENCES app_user (user_id)
);

-- What the limits did to a client on one day. TEST and LIVE have their own rows.
CREATE TABLE client_day (
    client_id     bigint      NOT NULL REFERENCES client_account (client_id) ON DELETE CASCADE,
    mode          app_mode    NOT NULL,
    day           date        NOT NULL,
    -- Set while the client gets no new trades (rules 26 and 30).
    stopped_by    limit_side,
    stop_limit    bigint CHECK (stop_limit > 0),
    stop_result   numeric(20, 4),
    stopped_at    timestamptz,
    stop_closes   boolean,
    -- What an admin allowed for the rest of the day instead of the normal limit (rule 31). Never both of one side.
    loss_today    bigint CHECK (loss_today > 0),
    no_loss_limit boolean     NOT NULL,
    profit_today  bigint CHECK (profit_today > 0),
    no_profit_limit boolean   NOT NULL,
    -- The one warning of the day (rule 29).
    warned_at     timestamptz,
    created_at    timestamptz NOT NULL,
    updated_at    timestamptz NOT NULL,
    PRIMARY KEY (client_id, mode, day),
    CHECK (num_nonnulls(stopped_by, stop_limit, stop_result, stopped_at, stop_closes) IN (0, 5)),
    CHECK (NOT (no_loss_limit AND loss_today IS NOT NULL)),
    CHECK (NOT (no_profit_limit AND profit_today IS NOT NULL))
);

-- What the app opened for a client and did not close with the master, with a sign, until a person corrects or closes it.
-- It is not in `held` and `filled` any more.
ALTER TABLE client_position ADD COLUMN left_open bigint NOT NULL DEFAULT 0;

-- What a person took over from the broker into the count of a master, because no trade that was read shows it (rules 20
-- to 23): older positions, and trades that the dealer software moved to another account.
CREATE TABLE master_take_over (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    master_id   bigint             NOT NULL REFERENCES master (master_id),
    segment     market_segment     NOT NULL,
    symbol      text               NOT NULL,
    series      text,
    expiry      date,
    strike      numeric(20, 4),
    option_type option_type,
    -- What is added to the count, with a sign. Not the new position.
    units       bigint             NOT NULL CHECK (units <> 0),
    day         date               NOT NULL,
    -- The files that were read then. Another kind that is switched on later can hold trades that stand behind the units.
    kinds       master_file_kind[] NOT NULL,
    taken_at    timestamptz        NOT NULL,
    taken_by    text               NOT NULL REFERENCES app_user (user_id),
    -- Set when the files are read in another way: they can show now what was taken over.
    ended_at    timestamptz,
    CHECK ((strike IS NULL) = (option_type IS NULL)),
    CHECK (option_type IS NULL OR expiry IS NOT NULL)
);
CREATE INDEX master_take_over_now ON master_take_over (master_id) WHERE ended_at IS NULL;

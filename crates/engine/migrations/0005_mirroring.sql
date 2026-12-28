-- TEST mirroring (brief of part 5; the rule numbers are its numbers). Units have a sign: above zero bought, below zero
-- sold. TEST and LIVE are kept apart in every table (rule 6); app_mode gets 'live' in part 6. Clients can be deleted, so the records keep their names.

CREATE TYPE mirror_run AS ENUM ('stopped', 'running', 'paused');
CREATE TYPE order_state AS ENUM ('waiting', 'sent', 'part_filled', 'filled', 'cancelled', 'refused', 'unclear', 'not_sent');
CREATE TYPE order_why AS ENUM ('mirror', 'correct', 'close', 'risk');
CREATE TYPE missed_kind AS ENUM ('entry', 'left_open');
CREATE TYPE waits_why AS ENUM ('joined_later', 'missed', 'recounted', 'closed', 'limit');
CREATE TYPE problem_light AS ENUM ('warn', 'bad');

-- Set when mirroring was given the trade. Everything that was read before there was mirroring is never mirrored.
ALTER TABLE master_trade ADD COLUMN passed_on_at timestamptz;
UPDATE master_trade SET passed_on_at = read_at;

-- Whether mirroring runs (rule 1). One row.
CREATE TABLE mirror_state (
    is_only     boolean     PRIMARY KEY DEFAULT true CHECK (is_only),
    mode        app_mode    NOT NULL,
    run         mirror_run  NOT NULL,
    since       timestamptz NOT NULL,
    -- The person; NULL when the app stopped it by itself.
    changed_by  text        REFERENCES app_user (user_id),
    -- Why the app stopped it.
    words       text,
    -- The Indian day whose results are counted (rule 14).
    trading_day date        NOT NULL
);

-- The rules a person can change (rule 22). One row.
CREATE TABLE mirror_rule (
    is_only            boolean       PRIMARY KEY DEFAULT true CHECK (is_only),
    limit_percent      numeric(5, 2) NOT NULL CHECK (limit_percent BETWEEN 0.1 AND 10),
    opening_orders     integer       NOT NULL CHECK (opening_orders BETWEEN 1 AND 200),
    entry_waits        integer       NOT NULL CHECK (entry_waits BETWEEN 5 AND 300),
    mis_stop_nse_fo    time          NOT NULL,
    mis_stop_bse_fo    time          NOT NULL,
    mis_stop_nse_cash  time          NOT NULL,
    mis_stop_bse_cash  time          NOT NULL,
    shows_message      boolean       NOT NULL,
    plays_sound        boolean       NOT NULL,
    also_yellow        boolean       NOT NULL,
    version            bigint        NOT NULL,
    updated_at         timestamptz   NOT NULL,
    updated_by         text          NOT NULL REFERENCES app_user (user_id)
);

-- One change of a master's position in one contract, from the trades of one reading (rule 7).
CREATE TABLE master_step (
    step_id      bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    master_id    bigint         NOT NULL REFERENCES master (master_id),
    mode         app_mode       NOT NULL,
    day          date           NOT NULL,
    segment      market_segment NOT NULL,
    symbol       text           NOT NULL,
    series       text,
    expiry       date,
    strike       numeric(20, 4),
    option_type  option_type,
    product      trade_product  NOT NULL,
    bought       bigint         NOT NULL CHECK (bought >= 0),
    sold         bigint         NOT NULL CHECK (sold >= 0),
    units_before bigint         NOT NULL,
    units_after  bigint         NOT NULL,
    -- The average of its trades.
    price        numeric(20, 4) NOT NULL,
    -- Of the last trade.
    traded_at    timestamptz    NOT NULL,
    read_at      timestamptz    NOT NULL
);
CREATE INDEX master_step_day ON master_step (mode, day, step_id);

CREATE TABLE master_step_trade (
    step_id  bigint NOT NULL REFERENCES master_step (step_id),
    trade_id bigint NOT NULL REFERENCES master_trade (id),
    PRIMARY KEY (step_id, trade_id)
);

-- What each client got from a step (rules 17 and 18).
CREATE TABLE step_result (
    step_id      bigint NOT NULL REFERENCES master_step (step_id),
    client_id    bigint NOT NULL,
    client_name  text   NOT NULL,
    size         text   NOT NULL,
    held         bigint NOT NULL,
    target       bigint NOT NULL,
    missed       missed_kind,
    missed_units bigint CHECK ((missed IS NULL) = (missed_units IS NULL)),
    -- Why nothing, or not everything, was mirrored.
    words        text,
    PRIMARY KEY (step_id, client_id)
);
CREATE INDEX step_result_client ON step_result (client_id, step_id);

CREATE TABLE client_order (
    order_id        bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    mode            app_mode       NOT NULL,
    client_id       bigint         NOT NULL,
    client_name     text           NOT NULL,
    -- NULL for a position that no master has (a Close by hand).
    master_id       bigint         REFERENCES master (master_id),
    step_id         bigint         REFERENCES master_step (step_id),
    why             order_why      NOT NULL,
    -- The person, when one asked for it.
    asked_by        text           REFERENCES app_user (user_id),
    segment         market_segment NOT NULL,
    symbol          text           NOT NULL,
    series          text,
    expiry          date,
    strike          numeric(20, 4),
    option_type     option_type,
    product         trade_product  NOT NULL,
    units           bigint         NOT NULL CHECK (units <> 0),
    opens           boolean        NOT NULL,
    limit_price     numeric(20, 4) NOT NULL CHECK (limit_price > 0),
    state           order_state    NOT NULL,
    -- What stands on the order at the broker: fixed letters and random signs, never a number of this database.
    app_tag         text           NOT NULL UNIQUE,
    broker_order_id text,
    -- The order whose rest this one sends again.
    replaces        bigint         REFERENCES client_order (order_id),
    words           text,
    created_at      timestamptz    NOT NULL,
    sent_at         timestamptz,
    ended_at        timestamptz
);
CREATE INDEX client_order_step ON client_order (step_id);
CREATE INDEX client_order_open ON client_order (mode, client_id) WHERE ended_at IS NULL;
CREATE INDEX client_order_time ON client_order (mode, created_at);

CREATE TABLE order_fill (
    fill_id         bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    order_id        bigint         NOT NULL REFERENCES client_order (order_id),
    broker_trade_id text,
    units           bigint         NOT NULL CHECK (units <> 0),
    price           numeric(20, 4) NOT NULL CHECK (price > 0),
    at              timestamptz    NOT NULL
);
CREATE INDEX order_fill_order ON order_fill (order_id);

-- What each client holds from this app and should hold. Only mirroring writes here.
CREATE TABLE client_position (
    mode         app_mode       NOT NULL,
    client_id    bigint         NOT NULL,
    master_id    bigint         NOT NULL REFERENCES master (master_id),
    segment      market_segment NOT NULL,
    symbol       text           NOT NULL,
    series       text,
    expiry       date,
    strike       numeric(20, 4),
    option_type  option_type,
    -- The master's; the client's own orders can have another one.
    product      trade_product  NOT NULL,
    traded_as    trade_product  NOT NULL,
    held         bigint         NOT NULL,
    target       bigint         NOT NULL,
    is_waiting   boolean        NOT NULL,
    -- Why the client waits until the master is flat.
    waits_why    waits_why,
    waits_words  text,
    -- What was filled, and the money of today (rule 23).
    filled       bigint         NOT NULL,
    average      numeric        NOT NULL,
    closed_today numeric        NOT NULL,
    filled_at    timestamptz,
    -- The last price known, from which the next day's result counts (rule 14).
    last_price   numeric(20, 4),
    updated_at   timestamptz    NOT NULL,
    CHECK ((waits_why IS NULL) = (waits_words IS NULL)),
    UNIQUE NULLS NOT DISTINCT (mode, client_id, master_id, segment, symbol, series, expiry, strike, option_type, product)
);

-- What went wrong, in plain words with what to do (rule 20).
CREATE TABLE problem (
    problem_id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- NULL when it has nothing to do with TEST or LIVE.
    mode       app_mode,
    kind       text          NOT NULL,
    -- One open problem for each key, so that the same thing is not told twice.
    key        text          NOT NULL,
    light      problem_light NOT NULL,
    title      text          NOT NULL,
    details    text,
    to_do      text          NOT NULL,
    client_id  bigint,
    step_id    bigint        REFERENCES master_step (step_id),
    raised_at  timestamptz   NOT NULL,
    done_at    timestamptz,
    -- The person; NULL when it was solved by itself.
    done_by    text          REFERENCES app_user (user_id),
    CHECK (done_by IS NULL OR done_at IS NOT NULL)
);
CREATE UNIQUE INDEX problem_open ON problem (key) WHERE done_at IS NULL;
CREATE INDEX problem_time ON problem (raised_at);

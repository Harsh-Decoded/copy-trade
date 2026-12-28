-- Part 4: the XTS log ins, the client accounts, the Market Data log in and the daily contract list. Keys, secrets and
-- session tokens are only in the computer's key store. Quantities are exchange units; times are UTC; days are Indian days.

CREATE TYPE xts_key_kind AS ENUM ('investor', 'dealer');
CREATE TYPE why_logged_out AS ENUM ('logged_out', 'key_taken', 'key_refused', 'unsteady');
CREATE TYPE size_rounding AS ENUM ('down', 'nearest');
CREATE TYPE trade_product AS ENUM ('nrml', 'mis', 'cnc');

CREATE TABLE xts_log_in (
    log_in_id    bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name         text         NOT NULL CHECK (char_length(name) BETWEEN 1 AND 60),
    server       text         NOT NULL CHECK (server ~ '^https?://'),
    -- NULL sends none with the host lookup.
    api_version  text CHECK (api_version ~ '^[A-Za-z0-9._-]{1,40}$'),
    -- What the broker answered at the last log in.
    user_id      text         NOT NULL,
    kind         xts_key_kind NOT NULL,
    client_codes text[]       NOT NULL,
    segments     text[]       NOT NULL,
    -- Why the app does not log in by itself, until a person does (rules 6 to 8); kept over a restart.
    stays_out    why_logged_out,
    out_since    timestamptz,
    out_words    text,
    version      bigint       NOT NULL DEFAULT 1,
    created_at   timestamptz  NOT NULL,
    updated_at   timestamptz  NOT NULL,
    updated_by   text         NOT NULL REFERENCES app_user (user_id),
    CHECK ((stays_out IS NULL) = (out_since IS NULL))
);
CREATE UNIQUE INDEX xts_log_in_name ON xts_log_in (lower(name));

CREATE TABLE client_account (
    client_id        bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- A log in is deleted only when no client uses it (rule 16).
    log_in_id        bigint           NOT NULL REFERENCES xts_log_in (log_in_id) ON DELETE RESTRICT,
    name             text             NOT NULL CHECK (char_length(name) BETWEEN 1 AND 60),
    -- NULL is the dealer's own account (PRO). Codes are stored in capital letters.
    code             text CHECK (code <> '' AND code = upper(code)),
    is_on            boolean          NOT NULL,
    -- One of the two: times the master, or the same number of lots for every trade.
    multiple         numeric(4, 2) CHECK (multiple BETWEEN 0.25 AND 5),
    fixed_lots       integer CHECK (fixed_lots > 0),
    rounding         size_rounding    NOT NULL,
    at_least_one_lot boolean          NOT NULL,
    largest_position bigint CHECK (largest_position > 0),
    largest_order    bigint CHECK (largest_order > 0),
    segments         market_segment[] NOT NULL CHECK (cardinality(segments) > 0),
    products         trade_product[]  NOT NULL CHECK (cardinality(products) > 0),
    other_product    trade_product,
    low_funds        numeric(16, 2)   NOT NULL CHECK (low_funds >= 0),
    version          bigint           NOT NULL DEFAULT 1,
    created_at       timestamptz      NOT NULL,
    updated_at       timestamptz      NOT NULL,
    updated_by       text             NOT NULL REFERENCES app_user (user_id),
    CHECK ((multiple IS NULL) <> (fixed_lots IS NULL))
);
-- Rule 10: a client code once in the app, a dealer's own account once for each log in.
CREATE UNIQUE INDEX client_account_code ON client_account (code);
CREATE UNIQUE INDEX client_account_pro ON client_account (log_in_id) WHERE code IS NULL;
CREATE INDEX client_account_log_in ON client_account (log_in_id);

-- The one log in for prices and the contract list.
CREATE TABLE market_data_log_in (
    only_one   boolean     PRIMARY KEY DEFAULT true CHECK (only_one),
    server     text        NOT NULL CHECK (server ~ '^https?://'),
    user_id    text        NOT NULL,
    stays_out  why_logged_out,
    out_since  timestamptz,
    out_words  text,
    version    bigint      NOT NULL DEFAULT 1,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    updated_by text        NOT NULL REFERENCES app_user (user_id),
    CHECK ((stays_out IS NULL) = (out_since IS NULL))
);

-- The newest contract list of each segment. XTS gives it once a day, so a restart reads it from here; a list of an
-- earlier day is never used (rule 22).
CREATE TABLE contract_list (
    segment   market_segment PRIMARY KEY,
    day       date           NOT NULL,
    loaded_at timestamptz    NOT NULL,
    contracts bigint         NOT NULL CHECK (contracts > 0),
    unread    bigint         NOT NULL CHECK (unread >= 0)
);

CREATE TABLE listed_contract (
    segment     market_segment NOT NULL REFERENCES contract_list (segment) ON DELETE CASCADE,
    number      bigint         NOT NULL CHECK (number > 0),
    name        text           NOT NULL,
    symbol      text           NOT NULL,
    series      text,
    expiry      date,
    strike      numeric(20, 4),
    option_type option_type,
    lot         bigint         NOT NULL CHECK (lot > 0),
    price_step  numeric(20, 4) NOT NULL CHECK (price_step > 0),
    -- The quantity from which the exchange refuses an order.
    freeze_from bigint CHECK (freeze_from > 0),
    PRIMARY KEY (segment, number),
    CHECK ((strike IS NULL) = (option_type IS NULL)),
    CHECK ((expiry IS NULL) <> (series IS NULL))
);

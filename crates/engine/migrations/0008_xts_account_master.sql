-- Part 8: a master that is one XTS account. Its trades stand in master_trade beside those of the files, so counting and
-- mirroring stay one piece of code. Quantities are exchange units; times are UTC; days are Indian days.

-- How a trade is held: files do not say it, the broker does. F&O of files counts as NRML, shares as CNC (part 3, rule 11).
ALTER TABLE master_trade ADD COLUMN product trade_product;
UPDATE master_trade
SET product = (CASE WHEN segment IN ('nse_cash', 'bse_cash') THEN 'cnc' ELSE 'nrml' END)::trade_product;
ALTER TABLE master_trade ALTER COLUMN product SET NOT NULL;

-- An account's trades and unread rows come from no kind of file; "line" is their running number in the app.
ALTER TABLE master_trade ALTER COLUMN kind DROP NOT NULL;
ALTER TABLE master_line ALTER COLUMN kind DROP NOT NULL;
-- A row of the broker's list may not even say its segment.
ALTER TABLE master_line ALTER COLUMN segment DROP NOT NULL;

-- Each trade once by its number (rule 7), whatever the app remembers after a restart.
CREATE UNIQUE INDEX master_trade_of_account
    ON master_trade (master_id, count_no, day, segment, symbol, series, expiry, strike, option_type, side, trade_number)
    NULLS NOT DISTINCT WHERE kind IS NULL;

-- How the day's comparison with the broker's positions of earlier days ended (rule 13): they were the same, a person
-- decided about differences, or a person let the day go on without it.
CREATE TYPE master_comparison AS ENUM ('same', 'decided', 'went_on');

CREATE TABLE master_account (
    master_id   bigint           PRIMARY KEY REFERENCES master (master_id) ON DELETE CASCADE,
    -- A log in is deleted only when no master uses it (rule 5).
    log_in_id   bigint           NOT NULL REFERENCES xts_log_in (log_in_id) ON DELETE RESTRICT,
    account     text             NOT NULL CHECK (account <> '' AND account = upper(account)),
    segments    market_segment[] NOT NULL CHECK (cardinality(segments) > 0),
    -- The day of the set-up. Shares count from it, because the broker's list does not hold those of earlier days (rule 14).
    count_from  date             NOT NULL,
    -- Another account starts a new count; what was counted under the old number stays in the records.
    count_no    bigint           NOT NULL CHECK (count_no > 0),
    -- The day whose earlier positions were compared with the broker's list (rule 13).
    compared_on date             NOT NULL,
    compared_at timestamptz      NOT NULL,
    comparison  master_comparison NOT NULL,
    -- The last trading day whose list was read after its end. At the set-up it is the one before.
    read_to_end date             NOT NULL,
    version     bigint           NOT NULL DEFAULT 1,
    created_at  timestamptz      NOT NULL,
    updated_at  timestamptz      NOT NULL,
    updated_by  text             NOT NULL REFERENCES app_user (user_id)
);
CREATE INDEX master_account_log_in ON master_account (log_in_id);

-- What a person must decide about a contract, and what they decided (rules 13, 14 and 17). Never deleted.
CREATE TYPE master_question_about AS ENUM ('earlier', 'shares', 'missing');
CREATE TYPE master_answer AS ENUM ('broker', 'app');

CREATE TABLE master_question (
    id           bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    master_id    bigint                NOT NULL REFERENCES master (master_id) ON DELETE CASCADE,
    count_no     bigint                NOT NULL,
    day          date                  NOT NULL,
    about        master_question_about NOT NULL,
    segment      market_segment        NOT NULL,
    symbol       text                  NOT NULL,
    series       text,
    expiry       date,
    strike       numeric(20, 4),
    option_type  option_type,
    product      trade_product         NOT NULL,
    -- The position of earlier days as the app and the broker have it; the broker never names shares.
    app_units    bigint,
    broker_units bigint,
    -- The trade that the broker no longer lists.
    trade_id     bigint REFERENCES master_trade (id),
    asked_at     timestamptz           NOT NULL,
    answer       master_answer,
    answered_at  timestamptz,
    answered_by  text REFERENCES app_user (user_id),
    -- It went away by itself: the trade came back, or a newer comparison took its place.
    closed_at    timestamptz,
    -- The day's comparison left this contract out because of the missing trade. It is compared once that is settled.
    is_left_out  boolean               NOT NULL DEFAULT false CHECK (NOT is_left_out OR about = 'missing'),
    CHECK ((about = 'missing') = (trade_id IS NOT NULL)),
    CHECK ((about = 'missing') = (app_units IS NULL) AND (about = 'earlier') = (broker_units IS NOT NULL)),
    CHECK ((answer IS NULL) = (answered_at IS NULL) AND (answer IS NULL) = (answered_by IS NULL)),
    CHECK (answer IS NULL OR closed_at IS NULL)
);
CREATE INDEX master_question_open ON master_question (master_id, count_no) WHERE answer IS NULL AND closed_at IS NULL;
CREATE INDEX master_question_left_out ON master_question (master_id, count_no) WHERE is_left_out;

-- Changes of the position that no trade shows: earlier positions at the set-up, and answers of a person.
CREATE TABLE master_account_adjustment (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    master_id   bigint         NOT NULL REFERENCES master (master_id) ON DELETE CASCADE,
    count_no    bigint         NOT NULL,
    day         date           NOT NULL,
    segment     market_segment NOT NULL,
    symbol      text           NOT NULL,
    series      text,
    expiry      date,
    strike      numeric(20, 4),
    option_type option_type,
    product     trade_product  NOT NULL,
    -- What is added to the position: above zero bought, below zero sold.
    units       bigint         NOT NULL CHECK (units <> 0),
    -- NULL for those of the set-up.
    question_id bigint REFERENCES master_question (id),
    created_at  timestamptz    NOT NULL,
    created_by  text           NOT NULL REFERENCES app_user (user_id),
    -- Its segment was switched off; switched on again, the broker's list says what is held.
    withdrawn_at timestamptz
);
CREATE INDEX master_account_adjustment_of ON master_account_adjustment (master_id, count_no);

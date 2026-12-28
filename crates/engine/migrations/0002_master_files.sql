-- Part 3: the master's trade files. Quantities are exchange units; times are UTC; days are Indian days.

CREATE TYPE master_file_kind AS ENUM ('xts', 'gets');
CREATE TYPE market_segment AS ENUM ('nse_fo', 'bse_fo', 'nse_cash', 'bse_cash');
CREATE TYPE trade_side AS ENUM ('buy', 'sell');
CREATE TYPE option_type AS ENUM ('CE', 'PE');

-- Where the master's trades come from: one row for each kind of file that was set up.
CREATE TABLE master_source (
    kind       master_file_kind PRIMARY KEY,
    is_on      boolean          NOT NULL,
    account    text             NOT NULL CHECK (account <> ''),
    folder     text             NOT NULL CHECK (folder <> ''),
    count_from date             NOT NULL,
    segments   market_segment[] NOT NULL,
    -- Changed columns only: {"nse_fo": [layout, ...]}. A segment that is not named uses the usual ones.
    layouts    jsonb            NOT NULL DEFAULT '{}',
    -- Another account or other columns start a new count: the files are read again from "count from", and what was
    -- read under the old number stays in the records without counting.
    count_no   bigint           NOT NULL CHECK (count_no > 0),
    version    bigint           NOT NULL DEFAULT 1,
    created_at timestamptz      NOT NULL,
    updated_at timestamptz      NOT NULL,
    updated_by text             NOT NULL REFERENCES app_user (user_id)
);

-- How far each file was read. Saved together with the trades of those lines, so a trade counts once (rule 3).
CREATE TABLE master_file (
    kind        master_file_kind NOT NULL,
    count_no    bigint           NOT NULL,
    segment     market_segment   NOT NULL,
    day         date             NOT NULL,
    read_to     bigint           NOT NULL CHECK (read_to >= 0),
    lines       bigint           NOT NULL CHECK (lines >= 0),
    -- Trades of other accounts: a number, not stored (rule 4).
    other_lines bigint           NOT NULL CHECK (other_lines >= 0),
    -- Marks of the first bytes, the last bytes and all bytes that were read; they tell a file that was written again.
    head_mark   bigint           NOT NULL,
    end_mark    bigint           NOT NULL,
    whole_mark  bigint           NOT NULL,
    -- Read to the end on a later day; not looked at again.
    is_finished boolean          NOT NULL,
    created_at  timestamptz      NOT NULL,
    updated_at  timestamptz      NOT NULL,
    PRIMARY KEY (kind, count_no, segment, day)
);

CREATE TABLE master_trade (
    id           bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind         master_file_kind NOT NULL,
    count_no     bigint           NOT NULL,
    segment      market_segment   NOT NULL,
    day          date             NOT NULL,
    line         bigint           NOT NULL CHECK (line > 0),
    account      text             NOT NULL,
    trade_number text,
    order_number text,
    symbol       text             NOT NULL,
    series       text,
    expiry       date,
    strike       numeric(20, 4),
    option_type  option_type,
    side         trade_side       NOT NULL,
    units        bigint           NOT NULL CHECK (units > 0),
    price        numeric(20, 4)   NOT NULL CHECK (price > 0),
    traded_at    timestamptz      NOT NULL,
    read_at      timestamptz      NOT NULL,
    -- Set when a person decided that a file written again is right: this trade came from the earlier one (rule 14).
    withdrawn_at timestamptz,
    CHECK ((strike IS NULL) = (option_type IS NULL)),
    CHECK (option_type IS NULL OR expiry IS NOT NULL)
);
CREATE INDEX master_trade_file ON master_trade (kind, count_no, segment, day);

-- Lines that were not counted, with the reason (rules 5, 6 and 7), and days without a file.
CREATE TABLE master_line (
    id        bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind      master_file_kind NOT NULL,
    count_no  bigint           NOT NULL,
    segment   market_segment   NOT NULL,
    day       date             NOT NULL,
    line      bigint CHECK (line > 0),
    line_text text,
    reason    text             NOT NULL,
    -- One entry can stand for many lines with the same reason, such as last year's file under today's name.
    same_as   text,
    more      bigint           NOT NULL DEFAULT 0,
    read_at   timestamptz      NOT NULL,
    seen_at   timestamptz,
    seen_by   text REFERENCES app_user (user_id),
    CHECK ((seen_at IS NULL) = (seen_by IS NULL))
);
CREATE INDEX master_line_new ON master_line (kind, count_no) WHERE seen_at IS NULL;

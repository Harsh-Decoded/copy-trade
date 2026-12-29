-- Part 9: the app's own daily work: the end-of-day report, the backup, and deleting its old files. The backups
-- themselves are files; what each holds is written inside it, so a restored database never says anything wrong about them.

CREATE TABLE daily_use_setting (
    only_one        boolean     PRIMARY KEY DEFAULT true CHECK (only_one),
    -- Rule 19; Indian time.
    report_is_on    boolean     NOT NULL DEFAULT true,
    report_at       time        NOT NULL DEFAULT '16:00' CHECK (report_at BETWEEN '15:45' AND '23:30'),
    -- NULL is the folder "reports" in the app's data folder.
    report_folder   text CHECK (report_folder <> ''),
    -- Rule 24.
    keep_files_days integer     NOT NULL DEFAULT 365 CHECK (keep_files_days BETWEEN 30 AND 3650),
    -- Rule 28; NULL until an admin chooses one.
    second_folder   text CHECK (second_folder <> ''),
    version         bigint      NOT NULL DEFAULT 1,
    -- NULL until a person changes something.
    updated_at      timestamptz,
    updated_by      text REFERENCES app_user (user_id),
    -- The set-up guide: who opened the order rules and limits first (rules 2 and 3).
    rules_seen_at   timestamptz,
    rules_seen_by   text REFERENCES app_user (user_id),
    CHECK ((rules_seen_at IS NULL) = (rules_seen_by IS NULL))
);
INSERT INTO daily_use_setting DEFAULT VALUES;

-- One row for each restore, written into the restored database before it is used (rules 33 to 38).
CREATE TABLE restored_backup (
    restore_id     bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    restored_at    timestamptz NOT NULL,
    -- What the backup says about itself.
    backup_made_at timestamptz NOT NULL,
    backup_version text        NOT NULL,
    -- A new PC has no XTS keys, so the pages ask for them.
    on_new_pc      boolean     NOT NULL,
    -- The person on this PC, or the Windows user of a new one.
    restored_by    text        NOT NULL
);

-- What was held when a day ended and what the day brought, so that its report can also be made later, when the PC was off
-- in the evening. A day has a row here even when nobody held anything; days on which the app did not run have none.
CREATE TABLE day_end (
    mode     app_mode    NOT NULL,
    day      date        NOT NULL,
    -- When the app began the next day, or left the mode for the rest of the day.
    ended_at timestamptz NOT NULL,
    PRIMARY KEY (mode, day)
);
CREATE INDEX day_end_day ON day_end (day);
CREATE TABLE day_position (
    mode         app_mode       NOT NULL,
    day          date           NOT NULL,
    client_id    bigint         NOT NULL,
    master_id    bigint         NOT NULL REFERENCES master (master_id),
    segment      market_segment NOT NULL,
    symbol       text           NOT NULL,
    series       text,
    expiry       date,
    strike       numeric(20, 4),
    option_type  option_type,
    product      trade_product  NOT NULL,
    traded_as    trade_product  NOT NULL,
    held         bigint         NOT NULL,
    target       bigint         NOT NULL,
    waits_words  text,
    -- See the column of client_position.
    left_open    bigint         NOT NULL,
    filled       bigint         NOT NULL,
    average      numeric        NOT NULL,
    closed_today numeric        NOT NULL,
    last_price   numeric(20, 4),
    FOREIGN KEY (mode, day) REFERENCES day_end (mode, day)
);
CREATE INDEX day_position_day ON day_position (mode, day);

-- The end-of-day reports (rules 19 to 23): one for each day and mode, the newest replaces the one before. The app never
-- deletes one (rule 25); only the Excel files are deleted after some time.
CREATE TABLE day_report (
    day          date        NOT NULL,
    mode         app_mode    NOT NULL,
    made_at      timestamptz NOT NULL,
    -- The person; NULL when the app made it by itself.
    made_by      text REFERENCES app_user (user_id),
    -- Made more than some minutes after its time, or on a later day (rule 23).
    is_late      boolean     NOT NULL,
    content      jsonb       NOT NULL,
    -- The Excel file; NULL until it is written.
    file         text,
    -- Why the file is not where it should be, or not there at all.
    file_problem text,
    PRIMARY KEY (day, mode)
);

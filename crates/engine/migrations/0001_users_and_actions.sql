-- Users who may log in, and the record of every action (brief of part 1).

CREATE TYPE access_right AS ENUM ('everything', 'daily_work', 'only_look');
CREATE TYPE user_state AS ENUM ('on', 'switched_off', 'deleted');
CREATE TYPE colours AS ENUM ('dark', 'light', 'system');

-- A deleted user keeps its row, so the records keep the name and the user ID is never used again (rule 3).
CREATE TABLE app_user (
    user_id       text PRIMARY KEY CHECK (user_id ~ '^[a-z0-9._-]{2,30}$'),
    name          text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 60),
    access_right  access_right NOT NULL,
    state         user_state NOT NULL DEFAULT 'on',
    password_hash text,
    must_change   boolean NOT NULL,
    wrong_tries   integer NOT NULL DEFAULT 0 CHECK (wrong_tries >= 0),
    locked_until  timestamptz,
    last_login_at timestamptz,
    colours       colours NOT NULL DEFAULT 'dark',
    version       bigint NOT NULL DEFAULT 1,
    created_at    timestamptz NOT NULL,
    created_by    text REFERENCES app_user (user_id),
    updated_at    timestamptz NOT NULL,
    updated_by    text REFERENCES app_user (user_id),
    CONSTRAINT only_a_hash CHECK (password_hash LIKE '$argon2id$%'),
    CONSTRAINT deleted_has_no_password CHECK ((state = 'deleted') = (password_hash IS NULL))
);
COMMENT ON COLUMN app_user.must_change IS 'The password came from an admin: the person must choose an own one first.';
COMMENT ON COLUMN app_user.version IS 'Counts the changes an admin sees, so a second admin is told when the user changed meanwhile.';
COMMENT ON COLUMN app_user.created_by IS 'NULL for the first admin, who creates the own user.';

CREATE TYPE actor_kind AS ENUM ('person', 'system', 'windows_user', 'unknown');
CREATE TYPE action_result AS ENUM ('done', 'refused');
CREATE TYPE app_mode AS ENUM ('test');

-- Every action with the person, time, result and the values before and after (rule 10). Rows are only ever added:
-- triggers refuse UPDATE, DELETE and TRUNCATE. For the same reason there is no updated_at (a stated departure from
-- standard 11.4: a row that cannot change has no update time).
CREATE TABLE action_record (
    action_id    bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at           timestamptz NOT NULL,
    actor        actor_kind NOT NULL,
    user_id      text REFERENCES app_user (user_id),
    actor_name   text,
    access_right access_right,
    pc           text NOT NULL,
    action       text NOT NULL CHECK (action ~ '^[a-z_]{1,40}$'),
    result       action_result NOT NULL,
    reason       text CHECK (reason ~ '^[a-z_]{1,40}$'),
    subject      text,
    details      text NOT NULL,
    before       jsonb,
    after        jsonb,
    mode         app_mode NOT NULL,
    trace_id     uuid NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT a_person_is_named CHECK ((actor = 'person') = (user_id IS NOT NULL)),
    CONSTRAINT a_refusal_has_a_reason CHECK ((result = 'refused') = (reason IS NOT NULL))
);
COMMENT ON COLUMN action_record.actor_name IS 'The name at that time: the person''s, or the Windows user''s.';
COMMENT ON COLUMN action_record.access_right IS 'The person''s right at that time.';
COMMENT ON COLUMN action_record.subject IS 'What the action was about, such as a user ID.';
CREATE INDEX action_record_by_time ON action_record (at DESC, action_id DESC);
CREATE INDEX action_record_by_user ON action_record (user_id, at DESC);

CREATE FUNCTION refuse_record_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION '% on % is refused: records are only ever added', TG_OP, TG_TABLE_NAME
        USING ERRCODE = 'insufficient_privilege';
END
$$;

CREATE TRIGGER action_record_append_only BEFORE UPDATE OR DELETE ON action_record
    FOR EACH ROW EXECUTE FUNCTION refuse_record_change();
CREATE TRIGGER action_record_no_truncate BEFORE TRUNCATE ON action_record
    FOR EACH STATEMENT EXECUTE FUNCTION refuse_record_change();

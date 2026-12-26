CREATE TABLE requests.response_cuts (
    request_id   bigint      PRIMARY KEY,
    word         text        NOT NULL,
    word_start   integer     NOT NULL,
    sentence     text        NOT NULL,
    cut_at       timestamptz NOT NULL DEFAULT now(),
    judged_weasel     boolean,
    judged_probability real,
    judged_at    timestamptz,
    CONSTRAINT response_cuts_word_start_check CHECK (word_start >= 0),
    CONSTRAINT response_cuts_judged_whole CHECK (
        num_nonnulls(judged_weasel, judged_probability, judged_at) IN (0, 3))
);

COMMENT ON TABLE requests.response_cuts IS
    'The exact words at which the interceptor cut a reply, and what the decision model thought of the cut afterwards. The blind check asks about these cuts.';

CREATE TABLE requests.diagnostic_decisions (
    request_id           bigint      NOT NULL,
    category             text        NOT NULL,
    match_start          integer     NOT NULL,
    match_end            integer     NOT NULL,
    analyzer             text        NOT NULL,
    matched_text         text        NOT NULL,
    advice               text        NOT NULL,
    kept                 boolean     NOT NULL,
    decided_by           text        NOT NULL,
    written_as           text        NOT NULL,
    record_id            bigint,
    decided_at           timestamptz NOT NULL DEFAULT now(),
    delivered_at         timestamptz,
    delivered_request_id bigint,
    PRIMARY KEY (request_id, category, match_start),
    CONSTRAINT diagnostic_decisions_decided_by_check
        CHECK (decided_by IN ('place_rule', 'answer', 'no_answer')),
    CONSTRAINT diagnostic_decisions_written_as_check
        CHECK (written_as IN ('own_words', 'quoted', 'code', 'copied')),
    CONSTRAINT diagnostic_decisions_range_check CHECK (match_end >= match_start),
    CONSTRAINT diagnostic_decisions_only_kept_is_delivered
        CHECK (delivered_at IS NULL OR kept)
);

CREATE INDEX idx_diagnostic_decisions_decided_at
    ON requests.diagnostic_decisions (decided_at);
CREATE INDEX idx_diagnostic_decisions_dropped
    ON requests.diagnostic_decisions (request_id) WHERE NOT kept;

COMMENT ON TABLE requests.diagnostic_decisions IS
    'Every phrase finding as it was detected, whether it was kept, and when a reminder carried it. requests.diagnostics holds the findings in effect.';

-- #632: the call limiter's rate and ceiling windows per role, so a restart does not hand a role a
-- fresh window.
CREATE TABLE IF NOT EXISTS state.llm_limiter_windows (
    machine_uuid uuid NOT NULL,
    limiter text NOT NULL CHECK (limiter IN ('global', 'decisions')),
    "window" text NOT NULL CHECK ("window" IN ('rate', 'ceiling')),
    role text NOT NULL,
    used integer NOT NULL,
    window_start timestamptz NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (machine_uuid, limiter, "window", role)
);

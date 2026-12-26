-- Whether the app may change real exit orders. Both start off.
CREATE TABLE exit_switches (
    id       INTEGER PRIMARY KEY CHECK (id = 1),
    target   INTEGER NOT NULL CHECK (target IN (0, 1)),
    trailing INTEGER NOT NULL CHECK (trailing IN (0, 1))
) STRICT;
INSERT INTO exit_switches VALUES (1, 0, 0);

-- What auto exits know about an open trade, kept so that a restart carries on from there.
CREATE TABLE exit_states (
    trade_id   TEXT    PRIMARY KEY REFERENCES trades (id),
    -- The option this belongs to. If the trade is edited to another one, the state starts again.
    option     TEXT    NOT NULL,
    token      TEXT    NOT NULL,
    stop       INTEGER NOT NULL CHECK (stop > 0),
    -- How far the order's limit price sits below its trigger.
    gap        INTEGER NOT NULL CHECK (gap >= 0),
    best_close INTEGER,
    last_close INTEGER,
    at_target  INTEGER NOT NULL CHECK (at_target IN (0, 1)),
    finished   INTEGER NOT NULL CHECK (finished IN (0, 1))
) STRICT;

CREATE TABLE exit_log (
    id       INTEGER PRIMARY KEY,
    trade_id TEXT    NOT NULL REFERENCES trades (id),
    at       TEXT    NOT NULL,
    -- 1 for a real order, 0 for a paper trade.
    real     INTEGER NOT NULL CHECK (real IN (0, 1)),
    message  TEXT    NOT NULL
) STRICT;

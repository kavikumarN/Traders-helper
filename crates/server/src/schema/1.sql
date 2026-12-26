-- Money and prices are in paise. Times are IST wall-clock text, so they sort correctly.
CREATE TABLE settings (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    body    TEXT    NOT NULL CHECK (json_valid(body)),
    version INTEGER NOT NULL CHECK (version > 0)
) STRICT;

CREATE TABLE trades (
    id             TEXT    PRIMARY KEY CHECK (length(id) = 36),
    version        INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    one_r          INTEGER NOT NULL CHECK (one_r > 0),
    void_reason    TEXT    CHECK (length(void_reason) > 0),
    mode           TEXT    NOT NULL CHECK (mode IN ('live', 'paper')),
    setup          TEXT    NOT NULL CHECK (setup IN ('pullback', 'opening_range', 'other')),
    side           TEXT    NOT NULL CHECK (side IN ('CE', 'PE')),
    strike         INTEGER NOT NULL CHECK (strike > 0),
    expiry         TEXT    NOT NULL,
    moneyness      TEXT    NOT NULL CHECK (moneyness IN ('atm', 'itm1', 'other')),
    lots           INTEGER NOT NULL CHECK (lots > 0),
    lot_size       INTEGER NOT NULL CHECK (lot_size > 0),
    entry_at       TEXT    NOT NULL,
    entry_premium  INTEGER NOT NULL CHECK (entry_premium > 0),
    stop_premium   INTEGER CHECK (stop_premium > 0 AND stop_premium < entry_premium),
    target_premium INTEGER CHECK (target_premium > entry_premium),
    index_entry    INTEGER CHECK (index_entry > 0),
    index_stop     INTEGER CHECK (index_stop > 0),
    index_target   INTEGER CHECK (index_target > 0),
    rules          TEXT    NOT NULL CHECK (json_valid(rules)),
    reason         TEXT    NOT NULL,
    exit_at        TEXT    CHECK (exit_at >= entry_at),
    exit_premium   INTEGER CHECK (exit_premium >= 0),
    exit_reason    TEXT    CHECK (exit_reason IN ('stop', 'index_close', 'four_candles', 'target', 'time_exit', 'manual')),
    charges        INTEGER CHECK (charges >= 0),
    notes          TEXT    NOT NULL,
    CHECK ((exit_at IS NULL) = (exit_premium IS NULL)),
    CHECK (exit_at IS NOT NULL OR exit_reason IS NULL)
) STRICT;

CREATE TABLE screenshots (
    trade_id TEXT PRIMARY KEY REFERENCES trades (id),
    mime     TEXT NOT NULL CHECK (mime IN ('image/png', 'image/jpeg', 'image/webp')),
    bytes    BLOB NOT NULL
) STRICT;

CREATE TABLE cash_flows (
    id     TEXT    PRIMARY KEY CHECK (length(id) = 36),
    date   TEXT    NOT NULL,
    amount INTEGER NOT NULL CHECK (amount <> 0),
    note   TEXT    NOT NULL
) STRICT;

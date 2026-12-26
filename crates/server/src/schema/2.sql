-- Closed one-minute candles from Alice Blue. Indices have no volume of their own.
CREATE TABLE minutes (
    time   TEXT    NOT NULL,
    symbol TEXT    NOT NULL,
    open   INTEGER NOT NULL CHECK (open > 0),
    high   INTEGER NOT NULL CHECK (high >= open AND high >= close),
    low    INTEGER NOT NULL CHECK (low > 0 AND low <= open AND low <= close),
    close  INTEGER NOT NULL,
    volume INTEGER NOT NULL CHECK (volume >= 0),
    PRIMARY KEY (time, symbol)
) STRICT, WITHOUT ROWID;

-- One option chain as it stood at a minute. History can't be downloaded later.
CREATE TABLE option_snapshots (
    at     TEXT NOT NULL,
    expiry TEXT NOT NULL,
    body   TEXT NOT NULL CHECK (json_valid(body)),
    PRIMARY KEY (at, expiry)
) STRICT, WITHOUT ROWID;

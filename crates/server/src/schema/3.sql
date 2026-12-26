-- Whether the app and the trader's own chart gave the same answers for one 5-minute candle.
CREATE TABLE chart_checks (
    time   TEXT    PRIMARY KEY,
    agrees INTEGER NOT NULL CHECK (agrees IN (0, 1))
) STRICT, WITHOUT ROWID;

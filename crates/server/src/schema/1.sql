-- Money and prices are in paise. Times are India time, stored without a zone.
CREATE TABLE settings (
    id      bigint PRIMARY KEY CHECK (id = 1),
    body    jsonb  NOT NULL,
    version bigint NOT NULL CHECK (version > 0)
);

CREATE TABLE trades (
    id             text      PRIMARY KEY CHECK (length(id) = 36),
    version        bigint    NOT NULL DEFAULT 1 CHECK (version > 0),
    one_r          bigint    NOT NULL CHECK (one_r > 0),
    void_reason    text      CHECK (length(void_reason) > 0),
    mode           text      NOT NULL CHECK (mode IN ('live', 'paper')),
    setup          text      NOT NULL CHECK (setup IN ('pullback', 'opening_range', 'other')),
    side           text      NOT NULL CHECK (side IN ('CE', 'PE')),
    strike         bigint    NOT NULL CHECK (strike > 0),
    expiry         date      NOT NULL,
    moneyness      text      NOT NULL CHECK (moneyness IN ('atm', 'itm1', 'other')),
    lots           bigint    NOT NULL CHECK (lots > 0),
    lot_size       bigint    NOT NULL CHECK (lot_size > 0),
    entry_at       timestamp NOT NULL,
    entry_premium  bigint    NOT NULL CHECK (entry_premium > 0),
    stop_premium   bigint    CHECK (stop_premium > 0 AND stop_premium < entry_premium),
    target_premium bigint    CHECK (target_premium > entry_premium),
    index_entry    bigint    CHECK (index_entry > 0),
    index_stop     bigint    CHECK (index_stop > 0),
    index_target   bigint    CHECK (index_target > 0),
    rules          jsonb     NOT NULL,
    reason         text      NOT NULL,
    exit_at        timestamp CHECK (exit_at >= entry_at),
    exit_premium   bigint    CHECK (exit_premium >= 0),
    exit_reason    text      CHECK (exit_reason IN ('stop', 'index_close', 'four_candles', 'target', 'time_exit', 'manual')),
    charges        bigint    CHECK (charges >= 0),
    notes          text      NOT NULL,
    CHECK ((exit_at IS NULL) = (exit_premium IS NULL)),
    CHECK (exit_at IS NOT NULL OR exit_reason IS NULL)
);

CREATE TABLE screenshots (
    trade_id text  PRIMARY KEY REFERENCES trades (id),
    mime     text  NOT NULL CHECK (mime IN ('image/png', 'image/jpeg', 'image/webp')),
    bytes    bytea NOT NULL
);

CREATE TABLE cash_flows (
    id     text   PRIMARY KEY CHECK (length(id) = 36),
    date   date   NOT NULL,
    amount bigint NOT NULL CHECK (amount <> 0),
    note   text   NOT NULL
);

-- Closed one-minute candles from Alice Blue. Indices have no volume of their own.
CREATE TABLE minutes (
    time   timestamp NOT NULL,
    symbol text      NOT NULL,
    open   bigint    NOT NULL CHECK (open > 0),
    high   bigint    NOT NULL CHECK (high >= open AND high >= close),
    low    bigint    NOT NULL CHECK (low > 0 AND low <= open AND low <= close),
    close  bigint    NOT NULL,
    volume bigint    NOT NULL CHECK (volume >= 0),
    PRIMARY KEY (time, symbol)
);

-- One option chain as it stood at a minute. History can't be downloaded later.
CREATE TABLE option_snapshots (
    at     timestamp NOT NULL,
    expiry date      NOT NULL,
    body   jsonb     NOT NULL,
    PRIMARY KEY (at, expiry)
);

-- Whether the app and the trader's own chart gave the same answers for one 5-minute candle.
CREATE TABLE chart_checks (
    time   timestamp PRIMARY KEY,
    agrees boolean   NOT NULL
);

-- The support and resistance the trader marked for a day. A target comes from these.
CREATE TABLE day_levels (
    day        date   PRIMARY KEY,
    resistance bigint CHECK (resistance > 0),
    support    bigint CHECK (support > 0)
);

-- Scheduled news that blocks entries for 30 minutes on each side.
CREATE TABLE events (
    id   text      PRIMARY KEY CHECK (length(id) = 36),
    at   timestamp NOT NULL,
    name text      NOT NULL CHECK (length(name) > 0)
);

-- What the trader decided about each of their rules when reviewing results.
CREATE TABLE rule_decisions (
    rule     text      PRIMARY KEY CHECK (length(rule) > 0),
    decision text      NOT NULL CHECK (decision IN ('keep', 'change', 'stop')),
    note     text      NOT NULL,
    at       timestamp NOT NULL
);

-- Whether the app may change real exit orders. Both start off.
CREATE TABLE exit_switches (
    id            bigint  PRIMARY KEY CHECK (id = 1),
    target        boolean NOT NULL,
    trailing_stop boolean NOT NULL
);
INSERT INTO exit_switches VALUES (1, false, false);

-- What auto exits know about an open trade, kept so that a restart carries on from there.
CREATE TABLE exit_states (
    trade_id   text    PRIMARY KEY REFERENCES trades (id),
    -- The option this belongs to. If the trade is edited to another one, the state starts again.
    option     text    NOT NULL,
    token      text    NOT NULL,
    stop       bigint  NOT NULL CHECK (stop > 0),
    -- How far the order's limit price sits below its trigger.
    gap        bigint  NOT NULL CHECK (gap >= 0),
    best_close bigint ,
    last_close bigint ,
    at_target  boolean NOT NULL,
    finished   boolean NOT NULL
);

CREATE TABLE exit_log (
    id       bigint    PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
    trade_id text      NOT NULL REFERENCES trades (id),
    at       timestamp NOT NULL,
    -- False for a paper trade.
    real     boolean   NOT NULL,
    message  text      NOT NULL
);

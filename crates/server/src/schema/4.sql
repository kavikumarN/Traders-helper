-- The support and resistance the trader marked for a day. A target comes from these.
CREATE TABLE day_levels (
    day        TEXT    PRIMARY KEY,
    resistance INTEGER CHECK (resistance > 0),
    support    INTEGER CHECK (support > 0)
) STRICT;

-- Scheduled news that blocks entries for 30 minutes on each side.
CREATE TABLE events (
    id   TEXT PRIMARY KEY CHECK (length(id) = 36),
    at   TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) > 0)
) STRICT;

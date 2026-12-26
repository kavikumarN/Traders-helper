-- What the trader decided about each of their rules when reviewing results.
CREATE TABLE rule_decisions (
    rule     TEXT PRIMARY KEY CHECK (length(rule) > 0),
    decision TEXT NOT NULL CHECK (decision IN ('keep', 'change', 'stop')),
    note     TEXT NOT NULL,
    at       TEXT NOT NULL
) STRICT;

use std::{collections::HashMap, path::Path};

use chrono::{NaiveDate, NaiveDateTime};
use domain::{Candle, CashFlow, Levels, Paise, Settings, Trade, TradeInput};
use rusqlite::{Connection, OptionalExtension, Row, named_params, params, types::Type};
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    error::AppError,
    exits::{ExitState, LogLine, Switches},
    review::Decision,
    signal::Event,
};

/// One script per version. A released script never changes; add a new one instead.
const SCHEMA: &[&str] = &[
    include_str!("schema/1.sql"),
    include_str!("schema/2.sql"),
    include_str!("schema/3.sql"),
    include_str!("schema/4.sql"),
    include_str!("schema/5.sql"),
    include_str!("schema/6.sql"),
];

pub struct Store {
    conn: Connection,
}

type Db<T> = Result<T, AppError>;

/// The text stored for an enum or date: its JSON form without the quotes.
fn text<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        other => unreachable!("not a text value: {other:?}"),
    }
}

fn parse<T: DeserializeOwned>(row: &Row, column: &str) -> rusqlite::Result<T> {
    let raw: Option<String> = row.get(column)?;
    let value = raw.map_or(serde_json::Value::Null, serde_json::Value::String);
    serde_json::from_value(value).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, Type::Text, format!("column {column}: {e}").into())
    })
}

fn parse_json<T: DeserializeOwned>(raw: String) -> rusqlite::Result<T> {
    serde_json::from_str(&raw).map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, e.into()))
}

fn read_trade(row: &Row) -> rusqlite::Result<Trade> {
    Ok(Trade {
        id: row.get("id")?,
        version: row.get("version")?,
        one_r: row.get("one_r")?,
        void_reason: row.get("void_reason")?,
        has_screenshot: row.get("has_screenshot")?,
        input: TradeInput {
            mode: parse(row, "mode")?,
            setup: parse(row, "setup")?,
            side: parse(row, "side")?,
            strike: row.get("strike")?,
            expiry: parse(row, "expiry")?,
            moneyness: parse(row, "moneyness")?,
            lots: row.get("lots")?,
            lot_size: row.get("lot_size")?,
            entry_at: parse(row, "entry_at")?,
            entry_premium: row.get("entry_premium")?,
            stop_premium: row.get("stop_premium")?,
            target_premium: row.get("target_premium")?,
            index_entry: row.get("index_entry")?,
            index_stop: row.get("index_stop")?,
            index_target: row.get("index_target")?,
            rules: parse_json(row.get("rules")?)?,
            reason: row.get("reason")?,
            exit_at: parse(row, "exit_at")?,
            exit_premium: row.get("exit_premium")?,
            exit_reason: parse(row, "exit_reason")?,
            charges: row.get("charges")?,
            notes: row.get("notes")?,
        },
    })
}

const SELECT_TRADE: &str = "SELECT t.*, s.trade_id IS NOT NULL AS has_screenshot
     FROM trades t LEFT JOIN screenshots s ON s.trade_id = t.id";

impl Store {
    pub fn open(path: &Path) -> Db<Self> {
        Self::prepare(Connection::open(path)?)
    }

    pub fn in_memory() -> Db<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(mut conn: Connection) -> Db<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let tx = conn.transaction()?;
        let version: usize = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let Some(missing) = SCHEMA.get(version..) else {
            return Err(AppError::Internal(format!(
                "the data file is version {version}, but this app supports version {}",
                SCHEMA.len()
            )));
        };
        for script in missing {
            tx.execute_batch(script)?;
        }
        if version == 0 {
            let body = serde_json::to_string(&Settings::default()).map_err(|e| AppError::Internal(e.to_string()))?;
            tx.execute("INSERT INTO settings (id, body, version) VALUES (1, ?1, 1)", [body])?;
        }
        tx.pragma_update(None, "user_version", SCHEMA.len())?;
        tx.commit()?;
        Ok(Self { conn })
    }

    pub fn ping(&self) -> Db<()> {
        Ok(self.conn.query_row("SELECT 1 FROM settings", [], |_| Ok(()))?)
    }

    pub fn settings(&self) -> Db<(Settings, i64)> {
        Ok(self.conn.query_row("SELECT body, version FROM settings", [], |r| {
            Ok((parse_json(r.get(0)?)?, r.get(1)?))
        })?)
    }

    pub fn save_settings(&self, settings: &Settings, version: i64) -> Db<()> {
        let body = serde_json::to_string(settings).map_err(|e| AppError::Internal(e.to_string()))?;
        let changed = self
            .conn
            .execute("UPDATE settings SET body = ?1, version = version + 1 WHERE version = ?2", params![body, version])?;
        if changed == 1 { Ok(()) } else { Err(AppError::Conflict) }
    }

    /// Newest first. The whole log is needed to work out limits; at two trades a day it stays small.
    pub fn trades(&self) -> Db<Vec<Trade>> {
        let mut statement = self.conn.prepare(&format!("{SELECT_TRADE} ORDER BY t.entry_at DESC, t.id DESC"))?;
        let trades = statement.query_map([], read_trade)?.collect::<Result<_, _>>()?;
        Ok(trades)
    }

    pub fn trade(&self, id: &str) -> Db<Trade> {
        self.conn
            .query_row(&format!("{SELECT_TRADE} WHERE t.id = ?1"), [id], read_trade)
            .optional()?
            .ok_or(AppError::NotFound)
    }

    /// Returns false if a trade with this id already exists, which makes a repeated save harmless.
    pub fn insert_trade(&self, id: &str, one_r: Paise, t: &TradeInput) -> Db<bool> {
        let exists: bool =
            self.conn.query_row("SELECT EXISTS (SELECT 1 FROM trades WHERE id = ?1)", [id], |r| r.get(0))?;
        if exists {
            return Ok(false);
        }
        self.write_trade(
            "INSERT INTO trades (id, one_r, mode, setup, side, strike, expiry, moneyness, lots, lot_size, entry_at,
                entry_premium, stop_premium, target_premium, index_entry, index_stop, index_target, rules, reason,
                exit_at, exit_premium, exit_reason, charges, notes)
             VALUES (:id, :one_r, :mode, :setup, :side, :strike, :expiry, :moneyness, :lots, :lot_size, :entry_at,
                :entry_premium, :stop_premium, :target_premium, :index_entry, :index_stop, :index_target, :rules, :reason,
                :exit_at, :exit_premium, :exit_reason, :charges, :notes)",
            id,
            one_r,
            t,
        )?;
        Ok(true)
    }

    pub fn update_trade(&self, id: &str, version: i64, one_r: Paise, t: &TradeInput) -> Db<()> {
        let tx = self.conn.unchecked_transaction()?;
        self.bump(id, version)?;
        self.write_trade(
            "UPDATE trades SET one_r = :one_r, mode = :mode, setup = :setup, side = :side, strike = :strike,
                expiry = :expiry, moneyness = :moneyness, lots = :lots, lot_size = :lot_size, entry_at = :entry_at,
                entry_premium = :entry_premium, stop_premium = :stop_premium, target_premium = :target_premium,
                index_entry = :index_entry, index_stop = :index_stop, index_target = :index_target, rules = :rules,
                reason = :reason, exit_at = :exit_at, exit_premium = :exit_premium, exit_reason = :exit_reason,
                charges = :charges, notes = :notes
             WHERE id = :id",
            id,
            one_r,
            t,
        )?;
        Ok(tx.commit()?)
    }

    pub fn void_trade(&self, id: &str, version: i64, reason: &str) -> Db<()> {
        let tx = self.conn.unchecked_transaction()?;
        self.bump(id, version)?;
        self.conn.execute("UPDATE trades SET void_reason = ?1 WHERE id = ?2", [reason, id])?;
        Ok(tx.commit()?)
    }

    fn bump(&self, id: &str, version: i64) -> Db<()> {
        let changed = self.conn.execute(
            "UPDATE trades SET version = version + 1 WHERE id = ?1 AND version = ?2 AND void_reason IS NULL",
            params![id, version],
        )?;
        if changed == 1 {
            return Ok(());
        }
        self.trade(id)?;
        Err(AppError::Conflict)
    }

    fn write_trade(&self, sql: &str, id: &str, one_r: Paise, t: &TradeInput) -> Db<()> {
        let rules = serde_json::to_string(&t.rules).map_err(|e| AppError::Internal(e.to_string()))?;
        self.conn.execute(
            sql,
            named_params! {
                ":id": id,
                ":one_r": one_r,
                ":mode": text(&t.mode),
                ":setup": text(&t.setup),
                ":side": text(&t.side),
                ":strike": t.strike,
                ":expiry": text(&t.expiry),
                ":moneyness": text(&t.moneyness),
                ":lots": t.lots,
                ":lot_size": t.lot_size,
                ":entry_at": text(&t.entry_at),
                ":entry_premium": t.entry_premium,
                ":stop_premium": t.stop_premium,
                ":target_premium": t.target_premium,
                ":index_entry": t.index_entry,
                ":index_stop": t.index_stop,
                ":index_target": t.index_target,
                ":rules": rules,
                ":reason": t.reason,
                ":exit_at": t.exit_at.as_ref().map(text),
                ":exit_premium": t.exit_premium,
                ":exit_reason": t.exit_reason.as_ref().map(text),
                ":charges": t.charges,
                ":notes": t.notes,
            },
        )?;
        Ok(())
    }

    pub fn save_screenshot(&self, id: &str, mime: &str, bytes: &[u8]) -> Db<()> {
        self.trade(id)?;
        self.conn.execute(
            "INSERT INTO screenshots (trade_id, mime, bytes) VALUES (?1, ?2, ?3)
             ON CONFLICT (trade_id) DO UPDATE SET mime = excluded.mime, bytes = excluded.bytes",
            params![id, mime, bytes],
        )?;
        Ok(())
    }

    pub fn screenshot(&self, id: &str) -> Db<(String, Vec<u8>)> {
        self.conn
            .query_row("SELECT mime, bytes FROM screenshots WHERE trade_id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
            .ok_or(AppError::NotFound)
    }

    /// Saves closed candles. Fetching a minute again replaces it, so a gap can be filled at any time.
    pub fn save_minutes(&self, symbol: &str, candles: &[Candle]) -> Db<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut insert = tx.prepare_cached("INSERT OR REPLACE INTO minutes VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
            for c in candles {
                insert.execute(params![text(&c.time), symbol, c.open, c.high, c.low, c.close, c.volume])?;
            }
        }
        Ok(tx.commit()?)
    }

    pub fn last_minutes(&self) -> Db<HashMap<String, NaiveDateTime>> {
        let mut statement = self.conn.prepare("SELECT symbol, MAX(time) AS time FROM minutes GROUP BY symbol")?;
        let last = statement.query_map([], |r| Ok((r.get(0)?, parse(r, "time")?)))?.collect::<Result<_, _>>()?;
        Ok(last)
    }

    /// Candles from `from` up to but not including `to`, oldest first.
    pub fn minutes(&self, symbol: &str, from: NaiveDateTime, to: NaiveDateTime) -> Db<Vec<Candle>> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT * FROM minutes WHERE time >= ?1 AND time < ?2 AND symbol = ?3 ORDER BY time")?;
        let candles = statement
            .query_map(params![text(&from), text(&to), symbol], |r| {
                Ok(Candle {
                    time: parse(r, "time")?,
                    open: r.get("open")?,
                    high: r.get("high")?,
                    low: r.get("low")?,
                    close: r.get("close")?,
                    volume: r.get("volume")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(candles)
    }

    /// The added-up volume of `symbols` in each minute, and how many of them traded.
    pub fn volumes(
        &self,
        symbols: &[&str],
        from: NaiveDateTime,
        to: NaiveDateTime,
    ) -> Db<Vec<(NaiveDateTime, i64, i64)>> {
        let symbols = serde_json::to_string(symbols).map_err(|e| AppError::Internal(e.to_string()))?;
        let mut statement = self.conn.prepare_cached(
            "SELECT time, SUM(volume) AS volume, COUNT(*) AS stocks FROM minutes
             WHERE time >= ?1 AND time < ?2 AND symbol IN (SELECT value FROM json_each(?3))
             GROUP BY time ORDER BY time",
        )?;
        let rows = statement
            .query_map(params![text(&from), text(&to), symbols], |r| {
                Ok((parse(r, "time")?, r.get("volume")?, r.get("stocks")?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    pub fn chart_checks(&self) -> Db<Vec<(NaiveDateTime, bool)>> {
        let mut statement = self.conn.prepare("SELECT time, agrees FROM chart_checks ORDER BY time")?;
        let checks = statement.query_map([], |r| Ok((parse(r, "time")?, r.get("agrees")?)))?.collect::<Result<_, _>>()?;
        Ok(checks)
    }

    pub fn save_chart_checks(&self, checks: &[(NaiveDateTime, bool)]) -> Db<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (time, agrees) in checks {
            tx.execute("INSERT OR REPLACE INTO chart_checks VALUES (?1, ?2)", params![text(time), agrees])?;
        }
        Ok(tx.commit()?)
    }

    pub fn clear_chart_checks(&self) -> Db<()> {
        self.conn.execute("DELETE FROM chart_checks", [])?;
        Ok(())
    }

    pub fn levels(&self, day: NaiveDate) -> Db<Levels> {
        let levels = self
            .conn
            .query_row("SELECT resistance, support FROM day_levels WHERE day = ?1", [text(&day)], |r| {
                Ok(Levels { resistance: r.get(0)?, support: r.get(1)? })
            })
            .optional()?;
        Ok(levels.unwrap_or_default())
    }

    pub fn save_levels(&self, day: NaiveDate, levels: Levels) -> Db<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO day_levels VALUES (?1, ?2, ?3)",
            params![text(&day), levels.resistance, levels.support],
        )?;
        Ok(())
    }

    /// Events from `day` on, soonest first.
    pub fn events(&self, day: NaiveDate) -> Db<Vec<Event>> {
        let mut statement = self.conn.prepare("SELECT id, at, name FROM events WHERE at >= ?1 ORDER BY at, id")?;
        let events = statement
            .query_map([text(&day)], |r| Ok(Event { id: r.get("id")?, at: parse(r, "at")?, name: r.get("name")? }))?
            .collect::<Result<_, _>>()?;
        Ok(events)
    }

    pub fn insert_event(&self, event: &Event) -> Db<()> {
        self.conn.execute(
            "INSERT INTO events (id, at, name) VALUES (?1, ?2, ?3) ON CONFLICT (id) DO NOTHING",
            params![event.id, text(&event.at), event.name],
        )?;
        Ok(())
    }

    pub fn delete_event(&self, id: &str) -> Db<()> {
        match self.conn.execute("DELETE FROM events WHERE id = ?1", [id])? {
            0 => Err(AppError::NotFound),
            _ => Ok(()),
        }
    }

    pub fn decisions(&self) -> Db<Vec<Decision>> {
        let mut statement = self.conn.prepare("SELECT rule, decision, note, at FROM rule_decisions ORDER BY rule")?;
        let decisions = statement
            .query_map([], |r| {
                Ok(Decision { rule: r.get("rule")?, decision: parse(r, "decision")?, note: r.get("note")?, at: parse(r, "at")? })
            })?
            .collect::<Result<_, _>>()?;
        Ok(decisions)
    }

    pub fn save_decision(&self, d: &Decision) -> Db<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO rule_decisions (rule, decision, note, at) VALUES (?1, ?2, ?3, ?4)",
            params![d.rule, text(&d.decision), d.note, text(&d.at)],
        )?;
        Ok(())
    }

    pub fn switches(&self) -> Db<Switches> {
        Ok(self.conn.query_row("SELECT target, trailing FROM exit_switches", [], |r| {
            Ok(Switches { target: r.get(0)?, trailing: r.get(1)? })
        })?)
    }

    pub fn save_switches(&self, s: Switches) -> Db<()> {
        self.conn.execute("UPDATE exit_switches SET target = ?1, trailing = ?2", params![s.target, s.trailing])?;
        Ok(())
    }

    pub fn exit_state(&self, trade_id: &str) -> Db<Option<ExitState>> {
        let state = self
            .conn
            .query_row("SELECT * FROM exit_states WHERE trade_id = ?1", [trade_id], |r| {
                Ok(ExitState {
                    option: r.get("option")?,
                    token: r.get("token")?,
                    stop: r.get("stop")?,
                    gap: r.get("gap")?,
                    best_close: r.get("best_close")?,
                    last_close: r.get("last_close")?,
                    at_target: r.get("at_target")?,
                    finished: r.get("finished")?,
                })
            })
            .optional()?;
        Ok(state)
    }

    pub fn save_exit_state(&self, trade_id: &str, s: &ExitState) -> Db<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO exit_states
                (trade_id, option, token, stop, gap, best_close, last_close, at_target, finished)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![trade_id, s.option, s.token, s.stop, s.gap, s.best_close, s.last_close, s.at_target, s.finished],
        )?;
        Ok(())
    }

    pub fn log_exit(&self, line: &LogLine) -> Db<()> {
        self.conn.execute(
            "INSERT INTO exit_log (trade_id, at, real, message) VALUES (?1, ?2, ?3, ?4)",
            params![line.trade_id, text(&line.at), line.real, line.message],
        )?;
        Ok(())
    }

    /// The latest lines, newest first.
    pub fn exit_log(&self) -> Db<Vec<LogLine>> {
        let mut statement = self.conn.prepare("SELECT * FROM exit_log ORDER BY id DESC LIMIT 100")?;
        let lines = statement
            .query_map([], |r| {
                Ok(LogLine { trade_id: r.get("trade_id")?, at: parse(r, "at")?, real: r.get("real")?, message: r.get("message")? })
            })?
            .collect::<Result<_, _>>()?;
        Ok(lines)
    }

    pub fn save_option_snapshot(&self, at: NaiveDateTime, expiry: NaiveDate, body: &str) -> Db<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO option_snapshots VALUES (?1, ?2, ?3)",
            params![text(&at), text(&expiry), body],
        )?;
        Ok(())
    }

    /// Minutes with a saved option chain on one day.
    pub fn option_snapshot_count(&self, day: NaiveDate) -> Db<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(DISTINCT at) FROM option_snapshots WHERE at LIKE ?1 || '%'",
            [text(&day)],
            |r| r.get(0),
        )?)
    }

    pub fn cash_flows(&self) -> Db<Vec<CashFlow>> {
        let mut statement = self.conn.prepare("SELECT id, date, amount, note FROM cash_flows ORDER BY date DESC, id")?;
        let flows = statement
            .query_map([], |r| {
                Ok(CashFlow { id: r.get("id")?, date: parse(r, "date")?, amount: r.get("amount")?, note: r.get("note")? })
            })?
            .collect::<Result<_, _>>()?;
        Ok(flows)
    }

    pub fn insert_cash_flow(&self, flow: &CashFlow) -> Db<()> {
        self.conn.execute(
            "INSERT INTO cash_flows (id, date, amount, note) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (id) DO NOTHING",
            params![flow.id, text(&flow.date), flow.amount, flow.note],
        )?;
        Ok(())
    }

    pub fn delete_cash_flow(&self, id: &str) -> Db<()> {
        match self.conn.execute("DELETE FROM cash_flows WHERE id = ?1", [id])? {
            0 => Err(AppError::NotFound),
            _ => Ok(()),
        }
    }
}

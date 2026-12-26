use std::{collections::HashMap, time::Duration};

use chrono::{Days, NaiveDate, NaiveDateTime, NaiveTime};
use domain::{Candle, CashFlow, Levels, Paise, Settings, Trade, TradeInput};
use postgres::{
    Client, Config, NoTls, Row,
    types::{Json, ToSql},
};
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    error::AppError,
    exits::{ExitState, LogLine, Switches},
    review::Decision,
    signal::Event,
};

/// One script per version. A released script never changes; add a new one instead.
const SCHEMA: &[&str] = &[include_str!("schema/1.sql")];
/// Any number, used by nothing else. It stops two copies of the app from preparing the database at once.
const SCHEMA_LOCK: i64 = 8787;

pub struct Store {
    config: Config,
    /// Only `None` while being dropped.
    client: Option<Client>,
}

type Db<T> = Result<T, AppError>;

/// The text stored for an enum: its JSON form without the quotes.
fn text<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        other => unreachable!("not a text value: {other:?}"),
    }
}

fn parse<T: DeserializeOwned>(row: &Row, column: &str) -> Db<T> {
    let raw: Option<String> = row.try_get(column)?;
    let value = raw.map_or(serde_json::Value::Null, serde_json::Value::String);
    serde_json::from_value(value).map_err(|e| AppError::Internal(format!("column {column}: {e}")))
}

fn read_trade(row: &Row) -> Db<Trade> {
    Ok(Trade {
        id: row.try_get("id")?,
        version: row.try_get("version")?,
        one_r: row.try_get("one_r")?,
        void_reason: row.try_get("void_reason")?,
        has_screenshot: row.try_get("has_screenshot")?,
        input: TradeInput {
            mode: parse(row, "mode")?,
            setup: parse(row, "setup")?,
            side: parse(row, "side")?,
            strike: row.try_get("strike")?,
            expiry: row.try_get("expiry")?,
            moneyness: parse(row, "moneyness")?,
            lots: row.try_get("lots")?,
            lot_size: row.try_get("lot_size")?,
            entry_at: row.try_get("entry_at")?,
            entry_premium: row.try_get("entry_premium")?,
            stop_premium: row.try_get("stop_premium")?,
            target_premium: row.try_get("target_premium")?,
            index_entry: row.try_get("index_entry")?,
            index_stop: row.try_get("index_stop")?,
            index_target: row.try_get("index_target")?,
            rules: row.try_get::<_, Json<_>>("rules")?.0,
            reason: row.try_get("reason")?,
            exit_at: row.try_get("exit_at")?,
            exit_premium: row.try_get("exit_premium")?,
            exit_reason: parse(row, "exit_reason")?,
            charges: row.try_get("charges")?,
            notes: row.try_get("notes")?,
        },
    })
}

const SELECT_TRADE: &str = "SELECT t.*, s.trade_id IS NOT NULL AS has_screenshot
     FROM trades t LEFT JOIN screenshots s ON s.trade_id = t.id";

/// Every column that a trade's form fills. `$1` is the id in both statements.
const TRADE_COLUMNS: &str = "one_r, mode, setup, side, strike, expiry, moneyness, lots, lot_size, entry_at,
    entry_premium, stop_premium, target_premium, index_entry, index_stop, index_target, rules, reason,
    exit_at, exit_premium, exit_reason, charges, notes";
const TRADE_VALUES: &str =
    "$2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, $22, $23, $24";

impl Store {
    /// Connects and brings the tables up to date. `url` is a Postgres address. This blocks, so call it
    /// off the async threads.
    pub fn open(url: &str) -> Db<Self> {
        let mut config: Config = url.parse()?;
        config.connect_timeout(Duration::from_secs(5))
            .tcp_user_timeout(Duration::from_secs(10));
        let client = connect(&config)?;
        let mut store = Self { config, client: Some(client) };
        store.prepare()?;
        Ok(store)
    }

    /// The connection, made again if the database restarted.
    fn client(&mut self) -> Db<&mut Client> {
        // A dropped connection shows only when it's used, so this asks first. It's a round trip on one computer.
        if self.client.as_mut().is_none_or(|c| c.is_valid(Duration::from_secs(2)).is_err()) {
            tracing::warn!("connecting to the database again");
            self.client = Some(connect(&self.config)?);
        }
        self.client.as_mut().ok_or_else(|| AppError::Internal("no database connection".into()))
    }

    fn prepare(&mut self) -> Db<()> {
        let mut tx = self.client()?.transaction()?;
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&SCHEMA_LOCK])?;
        tx.batch_execute("CREATE TABLE IF NOT EXISTS schema_version (version bigint NOT NULL)")?;
        let version: i64 = tx.query_one("SELECT COALESCE(MAX(version), 0) FROM schema_version", &[])?.try_get(0)?;
        let Some(missing) = usize::try_from(version).ok().and_then(|v| SCHEMA.get(v..)) else {
            return Err(AppError::Internal(format!(
                "the database is version {version}, but this app supports version {}",
                SCHEMA.len()
            )));
        };
        for script in missing {
            tx.batch_execute(script)?;
        }
        if version == 0 {
            tx.execute("INSERT INTO settings (id, body, version) VALUES (1, $1, 1)", &[&Json(Settings::default())])?;
        }
        if !missing.is_empty() {
            tx.execute("INSERT INTO schema_version VALUES ($1)", &[&(SCHEMA.len() as i64)])?;
        }
        Ok(tx.commit()?)
    }

    pub fn ping(&mut self) -> Db<()> {
        self.client()?.query_one("SELECT 1 FROM settings", &[])?;
        Ok(())
    }

    pub fn settings(&mut self) -> Db<(Settings, i64)> {
        let row = self.client()?.query_one("SELECT body, version FROM settings", &[])?;
        Ok((row.try_get::<_, Json<_>>(0)?.0, row.try_get(1)?))
    }

    pub fn save_settings(&mut self, settings: &Settings, version: i64) -> Db<()> {
        let changed = self.client()?.execute(
            "UPDATE settings SET body = $1, version = version + 1 WHERE version = $2",
            &[&Json(settings), &version],
        )?;
        if changed == 1 { Ok(()) } else { Err(AppError::Conflict) }
    }

    /// Newest first. The whole log is needed to work out limits; at two trades a day it stays small.
    pub fn trades(&mut self) -> Db<Vec<Trade>> {
        let rows = self.client()?.query(&format!("{SELECT_TRADE} ORDER BY t.entry_at DESC, t.id DESC"), &[])?;
        rows.iter().map(read_trade).collect()
    }

    pub fn trade(&mut self, id: &str) -> Db<Trade> {
        let row = self.client()?.query_opt(&format!("{SELECT_TRADE} WHERE t.id = $1"), &[&id])?;
        read_trade(&row.ok_or(AppError::NotFound)?)
    }

    /// Returns false if a trade with this id already exists, which makes a repeated save harmless.
    pub fn insert_trade(&mut self, id: &str, one_r: Paise, t: &TradeInput) -> Db<bool> {
        let sql =
            format!("INSERT INTO trades (id, {TRADE_COLUMNS}) VALUES ($1, {TRADE_VALUES}) ON CONFLICT (id) DO NOTHING");
        Ok(write_trade(self.client()?, &sql, id, one_r, t)? == 1)
    }

    pub fn update_trade(&mut self, id: &str, version: i64, one_r: Paise, t: &TradeInput) -> Db<()> {
        let sql = format!(
            "UPDATE trades SET version = version + 1, ({TRADE_COLUMNS}) = ({TRADE_VALUES})
             WHERE id = $1 AND version = {version} AND void_reason IS NULL"
        );
        let changed = write_trade(self.client()?, &sql, id, one_r, t)?;
        self.changed(id, changed)
    }

    pub fn void_trade(&mut self, id: &str, version: i64, reason: &str) -> Db<()> {
        let changed = self.client()?.execute(
            "UPDATE trades SET version = version + 1, void_reason = $1
             WHERE id = $2 AND version = $3 AND void_reason IS NULL",
            &[&reason, &id, &version],
        )?;
        self.changed(id, changed)
    }

    /// Tells a missing trade from one that was changed somewhere else.
    fn changed(&mut self, id: &str, rows: u64) -> Db<()> {
        if rows == 1 {
            return Ok(());
        }
        self.trade(id)?;
        Err(AppError::Conflict)
    }

    pub fn save_screenshot(&mut self, id: &str, mime: &str, bytes: &[u8]) -> Db<()> {
        self.trade(id)?;
        self.client()?.execute(
            "INSERT INTO screenshots (trade_id, mime, bytes) VALUES ($1, $2, $3)
             ON CONFLICT (trade_id) DO UPDATE SET mime = excluded.mime, bytes = excluded.bytes",
            &[&id, &mime, &bytes],
        )?;
        Ok(())
    }

    pub fn screenshot(&mut self, id: &str) -> Db<(String, Vec<u8>)> {
        let row = self.client()?.query_opt("SELECT mime, bytes FROM screenshots WHERE trade_id = $1", &[&id])?;
        let row = row.ok_or(AppError::NotFound)?;
        Ok((row.try_get(0)?, row.try_get(1)?))
    }

    /// Saves closed candles. Fetching a minute again replaces it, so a gap can be filled at any time.
    pub fn save_minutes(&mut self, symbol: &str, candles: &[Candle]) -> Db<()> {
        let times: Vec<NaiveDateTime> = candles.iter().map(|c| c.time).collect();
        let column = |value: fn(&Candle) -> i64| -> Vec<i64> { candles.iter().map(value).collect() };
        // One statement can't replace the same minute twice, so only the last of any repeats is kept.
        self.client()?.execute(
            "INSERT INTO minutes (symbol, time, open, high, low, close, volume)
             SELECT DISTINCT ON (time) $1::text, time, open, high, low, close, volume
             FROM unnest($2::timestamp[], $3::bigint[], $4::bigint[], $5::bigint[], $6::bigint[], $7::bigint[])
                WITH ORDINALITY AS c (time, open, high, low, close, volume, place)
             ORDER BY time, place DESC
             ON CONFLICT (time, symbol) DO UPDATE SET open = excluded.open, high = excluded.high,
                low = excluded.low, close = excluded.close, volume = excluded.volume",
            &[
                &symbol,
                &times,
                &column(|c| c.open),
                &column(|c| c.high),
                &column(|c| c.low),
                &column(|c| c.close),
                &column(|c| c.volume),
            ],
        )?;
        Ok(())
    }

    pub fn last_minutes(&mut self) -> Db<HashMap<String, NaiveDateTime>> {
        let rows = self.client()?.query("SELECT symbol, MAX(time) FROM minutes GROUP BY symbol", &[])?;
        rows.iter().map(|r| Ok((r.try_get(0)?, r.try_get(1)?))).collect()
    }

    /// Candles from `from` up to but not including `to`, oldest first.
    pub fn minutes(&mut self, symbol: &str, from: NaiveDateTime, to: NaiveDateTime) -> Db<Vec<Candle>> {
        let rows = self.client()?.query(
            "SELECT * FROM minutes WHERE time >= $1 AND time < $2 AND symbol = $3 ORDER BY time",
            &[&from, &to, &symbol],
        )?;
        let read = |r: &Row| {
            Ok(Candle {
                time: r.try_get("time")?,
                open: r.try_get("open")?,
                high: r.try_get("high")?,
                low: r.try_get("low")?,
                close: r.try_get("close")?,
                volume: r.try_get("volume")?,
            })
        };
        rows.iter().map(read).collect()
    }

    /// The added-up volume of `symbols` in each minute, and how many of them traded.
    pub fn volumes(
        &mut self,
        symbols: &[&str],
        from: NaiveDateTime,
        to: NaiveDateTime,
    ) -> Db<Vec<(NaiveDateTime, i64, i64)>> {
        let rows = self.client()?.query(
            "SELECT time, SUM(volume)::bigint, COUNT(*) FROM minutes
             WHERE time >= $1 AND time < $2 AND symbol = ANY($3)
             GROUP BY time ORDER BY time",
            &[&from, &to, &symbols],
        )?;
        rows.iter().map(|r| Ok((r.try_get(0)?, r.try_get(1)?, r.try_get(2)?))).collect()
    }

    pub fn chart_checks(&mut self) -> Db<Vec<(NaiveDateTime, bool)>> {
        let rows = self.client()?.query("SELECT time, agrees FROM chart_checks ORDER BY time", &[])?;
        rows.iter().map(|r| Ok((r.try_get(0)?, r.try_get(1)?))).collect()
    }

    pub fn save_chart_checks(&mut self, checks: &[(NaiveDateTime, bool)]) -> Db<()> {
        let mut tx = self.client()?.transaction()?;
        for (time, agrees) in checks {
            tx.execute(
                "INSERT INTO chart_checks VALUES ($1, $2) ON CONFLICT (time) DO UPDATE SET agrees = excluded.agrees",
                &[time, agrees],
            )?;
        }
        Ok(tx.commit()?)
    }

    pub fn clear_chart_checks(&mut self) -> Db<()> {
        self.client()?.execute("DELETE FROM chart_checks", &[])?;
        Ok(())
    }

    pub fn levels(&mut self, day: NaiveDate) -> Db<Levels> {
        let row = self.client()?.query_opt("SELECT resistance, support FROM day_levels WHERE day = $1", &[&day])?;
        row.map_or(Ok(Levels::default()), |r| Ok(Levels { resistance: r.try_get(0)?, support: r.try_get(1)? }))
    }

    pub fn save_levels(&mut self, day: NaiveDate, levels: Levels) -> Db<()> {
        self.client()?.execute(
            "INSERT INTO day_levels (day, resistance, support) VALUES ($1, $2, $3)
             ON CONFLICT (day) DO UPDATE SET resistance = excluded.resistance, support = excluded.support",
            &[&day, &levels.resistance, &levels.support],
        )?;
        Ok(())
    }

    /// Events from `day` on, soonest first.
    pub fn events(&mut self, day: NaiveDate) -> Db<Vec<Event>> {
        let rows = self
            .client()?
            .query("SELECT id, at, name FROM events WHERE at >= $1 ORDER BY at, id", &[&day.and_time(NaiveTime::MIN)])?;
        rows.iter().map(|r| Ok(Event { id: r.try_get(0)?, at: r.try_get(1)?, name: r.try_get(2)? })).collect()
    }

    pub fn insert_event(&mut self, event: &Event) -> Db<()> {
        self.client()?.execute(
            "INSERT INTO events (id, at, name) VALUES ($1, $2, $3) ON CONFLICT (id) DO NOTHING",
            &[&event.id, &event.at, &event.name],
        )?;
        Ok(())
    }

    pub fn delete_event(&mut self, id: &str) -> Db<()> {
        match self.client()?.execute("DELETE FROM events WHERE id = $1", &[&id])? {
            0 => Err(AppError::NotFound),
            _ => Ok(()),
        }
    }

    pub fn decisions(&mut self) -> Db<Vec<Decision>> {
        let rows = self.client()?.query("SELECT rule, decision, note, at FROM rule_decisions ORDER BY rule", &[])?;
        let read = |r: &Row| {
            Ok(Decision {
                rule: r.try_get("rule")?,
                decision: parse(r, "decision")?,
                note: r.try_get("note")?,
                at: r.try_get("at")?,
            })
        };
        rows.iter().map(read).collect()
    }

    pub fn save_decision(&mut self, d: &Decision) -> Db<()> {
        self.client()?.execute(
            "INSERT INTO rule_decisions (rule, decision, note, at) VALUES ($1, $2, $3, $4)
             ON CONFLICT (rule) DO UPDATE SET decision = excluded.decision, note = excluded.note, at = excluded.at",
            &[&d.rule, &text(&d.decision), &d.note, &d.at],
        )?;
        Ok(())
    }

    pub fn switches(&mut self) -> Db<Switches> {
        let row = self.client()?.query_one("SELECT target, trailing_stop FROM exit_switches", &[])?;
        Ok(Switches { target: row.try_get(0)?, trailing: row.try_get(1)? })
    }

    pub fn save_switches(&mut self, s: Switches) -> Db<()> {
        self.client()?.execute("UPDATE exit_switches SET target = $1, trailing_stop = $2", &[&s.target, &s.trailing])?;
        Ok(())
    }

    pub fn exit_state(&mut self, trade_id: &str) -> Db<Option<ExitState>> {
        let row = self.client()?.query_opt("SELECT * FROM exit_states WHERE trade_id = $1", &[&trade_id])?;
        let read = |r: Row| {
            Ok(ExitState {
                option: r.try_get("option")?,
                token: r.try_get("token")?,
                stop: r.try_get("stop")?,
                gap: r.try_get("gap")?,
                best_close: r.try_get("best_close")?,
                last_close: r.try_get("last_close")?,
                at_target: r.try_get("at_target")?,
                finished: r.try_get("finished")?,
            })
        };
        row.map(read).transpose()
    }

    pub fn save_exit_state(&mut self, trade_id: &str, s: &ExitState) -> Db<()> {
        self.client()?.execute(
            "INSERT INTO exit_states
                (trade_id, option, token, stop, gap, best_close, last_close, at_target, finished)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             ON CONFLICT (trade_id) DO UPDATE SET option = excluded.option, token = excluded.token,
                stop = excluded.stop, gap = excluded.gap, best_close = excluded.best_close,
                last_close = excluded.last_close, at_target = excluded.at_target, finished = excluded.finished",
            &[&trade_id, &s.option, &s.token, &s.stop, &s.gap, &s.best_close, &s.last_close, &s.at_target, &s.finished],
        )?;
        Ok(())
    }

    pub fn log_exit(&mut self, line: &LogLine) -> Db<()> {
        self.client()?.execute(
            "INSERT INTO exit_log (trade_id, at, real, message) VALUES ($1, $2, $3, $4)",
            &[&line.trade_id, &line.at, &line.real, &line.message],
        )?;
        Ok(())
    }

    /// The latest lines, newest first.
    pub fn exit_log(&mut self) -> Db<Vec<LogLine>> {
        let rows = self.client()?.query("SELECT * FROM exit_log ORDER BY id DESC LIMIT 100", &[])?;
        let read = |r: &Row| {
            Ok(LogLine {
                trade_id: r.try_get("trade_id")?,
                at: r.try_get("at")?,
                real: r.try_get("real")?,
                message: r.try_get("message")?,
            })
        };
        rows.iter().map(read).collect()
    }

    pub fn save_option_snapshot(&mut self, at: NaiveDateTime, expiry: NaiveDate, body: &serde_json::Value) -> Db<()> {
        self.client()?.execute(
            "INSERT INTO option_snapshots (at, expiry, body) VALUES ($1, $2, $3)
             ON CONFLICT (at, expiry) DO UPDATE SET body = excluded.body",
            &[&at, &expiry, body],
        )?;
        Ok(())
    }

    /// Minutes with a saved option chain on one day.
    pub fn option_snapshot_count(&mut self, day: NaiveDate) -> Db<i64> {
        let (from, to) = (day.and_time(NaiveTime::MIN), (day + Days::new(1)).and_time(NaiveTime::MIN));
        let row = self
            .client()?
            .query_one("SELECT COUNT(DISTINCT at) FROM option_snapshots WHERE at >= $1 AND at < $2", &[&from, &to])?;
        Ok(row.try_get(0)?)
    }

    pub fn cash_flows(&mut self) -> Db<Vec<CashFlow>> {
        let rows =
            self.client()?.query("SELECT id, date, amount, note FROM cash_flows ORDER BY date DESC, id", &[])?;
        let read = |r: &Row| {
            Ok(CashFlow { id: r.try_get(0)?, date: r.try_get(1)?, amount: r.try_get(2)?, note: r.try_get(3)? })
        };
        rows.iter().map(read).collect()
    }

    pub fn insert_cash_flow(&mut self, flow: &CashFlow) -> Db<()> {
        self.client()?.execute(
            "INSERT INTO cash_flows (id, date, amount, note) VALUES ($1, $2, $3, $4) ON CONFLICT (id) DO NOTHING",
            &[&flow.id, &flow.date, &flow.amount, &flow.note],
        )?;
        Ok(())
    }

    pub fn delete_cash_flow(&mut self, id: &str) -> Db<()> {
        match self.client()?.execute("DELETE FROM cash_flows WHERE id = $1", &[&id])? {
            0 => Err(AppError::NotFound),
            _ => Ok(()),
        }
    }
}

impl Drop for Store {
    /// Closing a connection blocks, which panics on an async thread, so it gets a thread of its own.
    fn drop(&mut self) {
        if let Some(client) = self.client.take() {
            let _ = std::thread::spawn(move || drop(client)).join();
        }
    }
}

fn connect(config: &Config) -> Db<Client> {
    let mut client = config.connect(NoTls)?;
    // A stuck query must not hold up the auto exits.
    client.batch_execute("SET statement_timeout = '15s'; SET lock_timeout = '5s'")?;
    Ok(client)
}

fn write_trade(client: &mut Client, sql: &str, id: &str, one_r: Paise, t: &TradeInput) -> Db<u64> {
    let (mode, setup, side, moneyness) = (text(&t.mode), text(&t.setup), text(&t.side), text(&t.moneyness));
    let (rules, exit_reason) = (Json(&t.rules), t.exit_reason.as_ref().map(text));
    let values: [&(dyn ToSql + Sync); 24] = [
        &id,
        &one_r,
        &mode,
        &setup,
        &side,
        &t.strike,
        &t.expiry,
        &moneyness,
        &t.lots,
        &t.lot_size,
        &t.entry_at,
        &t.entry_premium,
        &t.stop_premium,
        &t.target_premium,
        &t.index_entry,
        &t.index_stop,
        &t.index_target,
        &rules,
        &t.reason,
        &t.exit_at,
        &t.exit_premium,
        &exit_reason,
        &t.charges,
        &t.notes,
    ];
    Ok(client.execute(sql, &values)?)
}

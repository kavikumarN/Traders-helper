use chrono::{Duration, NaiveDateTime};
use domain::*;

fn at(minutes: i64) -> NaiveDateTime {
    "2026-12-28T09:15:00".parse::<NaiveDateTime>().unwrap() + Duration::minutes(minutes)
}

/// Candles from open, high, low and close in whole points above 26,000.
fn candles(rows: &[(i64, i64, i64, i64)]) -> Vec<Candle> {
    let price = |p: i64| (26_000 + p) * 100;
    rows.iter()
        .enumerate()
        .map(|(i, &(open, high, low, close))| Candle {
            time: at(5 * i as i64),
            open: price(open),
            high: price(high),
            low: price(low),
            close: price(close),
            volume: 0,
        })
        .collect()
}

/// (what, direction, candle that began it, candle that confirmed it)
fn found(rows: &[(i64, i64, i64, i64)]) -> Vec<(What, Direction, i64, i64)> {
    let index = |t: NaiveDateTime| (t - at(0)).num_minutes() / 5;
    structure(&candles(rows)).marks.iter().map(|m| (m.what, m.direction, index(m.from), index(m.confirmed))).collect()
}

const PEAK: [(i64, i64, i64, i64); 5] = [(0, 10, 0, 8), (8, 20, 6, 18), (18, 30, 12, 25), (25, 26, 12, 14), (14, 18, 8, 10)];

#[test]
fn a_wick_through_a_swing_high_is_a_sweep_and_a_close_is_a_break() {
    let mut rows = PEAK.to_vec();
    rows.push((10, 34, 9, 20));
    assert_eq!(found(&rows), [(What::Sweep { level: Level::Swing }, Direction::Down, 2, 5)]);

    *rows.last_mut().unwrap() = (10, 34, 9, 32);
    let marks = found(&rows);
    assert_eq!(marks[0], (What::BreakOfStructure, Direction::Up, 2, 5));
    // The candle at 4 was the last to close down before the move, and it holds the low.
    assert_eq!(marks[1], (What::OrderBlock, Direction::Up, 4, 5));
}

#[test]
fn a_break_against_the_trend_is_a_change_of_character() {
    let mut rows = PEAK.to_vec();
    // Breaks up, makes a swing low at candle 8, then closes below it.
    rows.extend([(10, 34, 9, 32), (32, 40, 30, 36), (36, 38, 28, 29), (29, 32, 20, 31), (31, 38, 22, 36), (36, 39, 23, 24), (24, 25, 10, 12)]);
    let marks = found(&rows);
    assert!(marks.contains(&(What::ChangeOfCharacter, Direction::Down, 8, 11)), "{marks:?}");
}

#[test]
fn equal_highs_and_fair_value_gaps() {
    let mut rows = PEAK.to_vec();
    rows.extend([(10, 20, 9, 18), (18, 28, 16, 24), (24, 25, 14, 15), (15, 16, 8, 9)]);
    assert!(found(&rows).contains(&(What::EqualLevels, Direction::Up, 2, 8)), "{:?}", found(&rows));
    let gap = found(&[(0, 10, 0, 9), (9, 40, 8, 38), (38, 50, 20, 45)]);
    assert_eq!(gap, [(What::FairValueGap, Direction::Up, 1, 2)]);
}

#[test]
fn yesterdays_high_can_be_swept() {
    let mut rows = candles(&[(0, 50, 0, 10), (10, 20, 5, 15), (15, 55, 14, 30)]);
    for c in &mut rows[1..] {
        c.time += Duration::days(1);
    }
    let marks = structure(&rows).marks;
    assert_eq!((marks[0].what, marks[0].direction), (What::Sweep { level: Level::PreviousDay }, Direction::Down));
    assert_eq!(marks[0].high, 26_050_00);
}

/// The promise the screen makes: what was confirmed at a candle is the same whatever comes later.
#[test]
fn confirmed_marks_never_change() {
    let wave = |i: i64| 60.0 * (i as f64 / 7.0).sin() + 25.0 * (i as f64 / 2.3).sin() + 11.0 * (i as f64 * 1.7).sin();
    let rows: Vec<_> = (0..200)
        .map(|i| {
            let (open, close) = (wave(i) as i64, wave(i + 1) as i64);
            (open, open.max(close) + (i * 7) % 9, open.min(close) - (i * 5) % 8, close)
        })
        .collect();
    let all = candles(&rows);
    let full = structure(&all).marks;
    for kind in ["sweep", "break_of_structure", "change_of_character", "order_block", "fair_value_gap", "equal_levels"] {
        assert!(full.iter().any(|m| serde_json::to_value(m).unwrap()["kind"] == kind), "no {kind}");
    }
    for end in 1..all.len() {
        let until = all[end - 1].time;
        let known: Vec<_> = full.iter().filter(|m| m.confirmed <= until).cloned().collect();
        assert_eq!(structure(&all[..end]).marks, known, "after {end} candles");
    }
}

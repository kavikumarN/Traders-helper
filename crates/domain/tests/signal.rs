use chrono::{Duration, NaiveDateTime};
use domain::*;

/// A rise from 26,000, then a two-candle dip to EMA 21 and a busy green candle back above EMA 9.
/// The last candle starts at 11:10 on Monday 28 December 2026.
fn setup() -> Vec<Candle> {
    let mut closes: Vec<i64> = (0..76).map(|i| 25800 + i * 2).collect();
    let mut last = *closes.last().unwrap();
    for step in (0..20).map(|_| 3).chain([-23, -5, 23]) {
        last += step;
        closes.push(last);
    }
    let first_day: NaiveDateTime = "2026-12-24T09:15:00".parse().unwrap();
    let second_day: NaiveDateTime = "2026-12-28T09:15:00".parse().unwrap();
    let mut open = closes[0] * 100;
    let count = closes.len();
    closes
        .into_iter()
        .enumerate()
        .map(|(i, close)| {
            let close = close * 100;
            let time = if i < 75 {
                first_day + Duration::minutes(5 * i as i64)
            } else {
                second_day + Duration::minutes(5 * (i as i64 - 75))
            };
            let c = Candle {
                time,
                open,
                high: open.max(close) + 1_00,
                low: open.min(close) - 1_00,
                close,
                volume: if i + 1 == count { 2000 } else { 1000 },
            };
            open = close;
            c
        })
        .collect()
}

fn study(candles: Vec<Candle>) -> Study {
    let complete = vec![true; candles.len()];
    Study::new(candles, &complete)
}

const LEVELS: Levels = Levels { resistance: Some(26100_00), support: Some(25500_00) };

fn signal(study: &Study, now: &str, levels: Levels) -> Option<Signal> {
    let expiries = ["2026-12-29", "2027-01-05"].map(|d| d.parse().unwrap());
    live_signal(study, now.parse().unwrap(), levels, &Settings::default(), 1_000_00, &expiries)
}

#[test]
fn a_complete_pullback_gives_a_ce_signal() {
    let study = study(setup());
    let last = study.candles.len() - 1;
    let ce = check_side(&study, last, Side::Ce, LEVELS, &Settings::default(), 1_000_00);
    assert_eq!(ce.rules, [Some(true); 5], "{ce:?} {:?}", &study.candles[last - 5..]);
    let pe = check_side(&study, last, Side::Pe, LEVELS, &Settings::default(), 1_000_00);
    assert_eq!((pe.rules[1], pe.rules[2]), (Some(false), Some(false)));

    let s = signal(&study, "2026-12-28T11:16:00", LEVELS).unwrap();
    assert_eq!((s.side, s.trigger), (Side::Ce, study.candles[last].high));
    // The close of 26,005 rounds to 26,000, and Monday buys next week's expiry.
    assert_eq!((s.atm_strike, s.itm_strike), (26000, 25950));
    assert_eq!(s.expiry, "2027-01-05".parse().ok());
    assert!(s.index_stop < study.candles[last - 1].low);
}

#[test]
fn a_signal_lasts_two_candles() {
    let study = study(setup());
    assert_eq!(study.candles.last().unwrap().time.to_string(), "2026-12-28 11:10:00");
    assert!(signal(&study, "2026-12-28T11:24:59", LEVELS).is_some());
    assert!(signal(&study, "2026-12-28T11:25:00", LEVELS).is_none());
}

#[test]
fn a_missing_level_or_a_near_one_blocks_the_signal() {
    let study = study(setup());
    let last = study.candles.len() - 1;
    let fifth = |levels| check_side(&study, last, Side::Ce, levels, &Settings::default(), 1_000_00).rules[4];
    assert_eq!(fifth(Levels::default()), None);
    let near = Levels { resistance: Some(study.candles[last].close + 10_00), support: None };
    assert_eq!(fifth(near), Some(false));
    assert!(signal(&study, "2026-12-28T11:16:00", Levels::default()).is_none());
    // A small risk limit makes the same stop too wide.
    assert_eq!(check_side(&study, last, Side::Ce, LEVELS, &Settings::default(), 200_00).rules[4], Some(false));
}

#[test]
fn quiet_volume_fails_rule_four() {
    let mut candles = setup();
    candles.last_mut().unwrap().volume = 900;
    let study = study(candles);
    let ce = check_side(&study, study.candles.len() - 1, Side::Ce, LEVELS, &Settings::default(), 1_000_00);
    assert_eq!(ce.rules, [Some(true), Some(true), Some(true), Some(false), Some(true)]);
}

#[test]
fn events_block_for_thirty_minutes_each_side() {
    let at = |t: &str| format!("2026-12-28T{t}").parse::<NaiveDateTime>().unwrap();
    assert!(near_event(at("09:30:00"), at("10:00:00")) && near_event(at("10:30:00"), at("10:00:00")));
    assert!(!near_event(at("10:30:01"), at("10:00:00")));
}

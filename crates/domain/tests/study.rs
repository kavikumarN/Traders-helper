use chrono::{Duration, NaiveDateTime};
use domain::*;

fn rising(count: i64) -> Vec<Candle> {
    let start: NaiveDateTime = "2026-12-28T09:15:00".parse().unwrap();
    (0..count)
        .map(|i| {
            let open = 26000_00 + i * 5_00;
            Candle {
                time: start + Duration::minutes(5 * i), open, high: open + 7_00, low: open - 2_00, close: open + 5_00,
                volume: 1000 + i,
            }
        })
        .collect()
}

#[test]
fn a_steady_rise_passes_the_ce_trend_only() {
    let study = Study::new(rising(60), &[true; 60]);
    assert_eq!((study.trend(48, Side::Ce), study.trend(59, Side::Ce)), (None, Some(true)), "EMA 50 needs 50 candles");
    assert_eq!((study.trend(59, Side::Pe), study.busy(59)), (Some(false), Some(true)));
}

#[test]
fn missing_volume_leaves_the_answer_unknown() {
    let mut complete = [true; 60];
    complete[45] = false;
    let study = Study::new(rising(60), &complete);
    assert_eq!((study.trend(59, Side::Ce), study.busy(59)), (None, None));
    assert_eq!(study.busy(44), Some(true));
}

#[test]
fn five_minute_candles_start_on_the_clock() {
    let start: NaiveDateTime = "2026-12-28T09:17:00".parse().unwrap();
    let minutes: Vec<Candle> = (0..6)
        .map(|i| Candle { time: start + Duration::minutes(i), open: 10, high: 12 + i, low: 9, close: 11, volume: 1 })
        .collect();
    let five = Candle::every(5, &minutes);
    let got: Vec<_> = five.iter().map(|c| (c.time.format("%H:%M").to_string(), c.high, c.volume)).collect();
    assert_eq!(got, vec![("09:15".into(), 14, 3), ("09:20".into(), 17, 3)]);
}

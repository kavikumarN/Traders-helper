use domain::{Candle, ema, vwap};

fn candle(time: &str, high: i64, low: i64, close: i64, volume: i64) -> Candle {
    Candle { time: format!("2026-12-{time}:00").parse().unwrap(), open: low, high, low, close, volume }
}

#[test]
fn ema_starts_from_a_simple_average() {
    let candles: Vec<_> = [10, 20, 30, 50].map(|c| candle("28T09:15", c, c, c, 1)).to_vec();
    // Seed (10+20+30)/3 = 20, then 20 + 0.5 * (50 - 20) = 35.
    assert_eq!(ema(&candles, 3), vec![None, None, Some(20.0), Some(35.0)]);
}

#[test]
fn vwap_weights_by_volume_and_restarts_each_day() {
    let candles = [
        candle("28T09:15", 100, 100, 100, 0),
        candle("28T09:20", 120, 90, 90, 1),
        candle("28T09:25", 200, 200, 200, 3),
        candle("29T09:15", 50, 50, 50, 5),
    ];
    assert_eq!(vwap(&candles), vec![None, Some(100.0), Some(175.0), Some(50.0)]);
}

#[test]
fn daily_candles_keep_the_open_close_and_extremes() {
    let candles = [
        candle("28T09:15", 110, 95, 100, 2),
        candle("28T09:20", 130, 90, 120, 3),
        candle("29T09:15", 50, 40, 45, 5),
    ];
    let days = Candle::daily(&candles);
    assert_eq!(days.len(), 2);
    assert_eq!((days[0].open, days[0].high, days[0].low, days[0].close, days[0].volume), (95, 130, 90, 120, 5));
}

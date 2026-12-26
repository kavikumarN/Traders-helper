use domain::*;

/// Entry 150, stop 136, target 178, so the first risk is 14 points. Charges are 1.10 a unit.
fn outcome(bars: &[(i64, i64, i64)]) -> Comparison {
    let bars = bars.iter().map(|&(high, low, close)| Bar { high: high * 100, low: low * 100, close: close * 100 }).collect();
    let input = TrailInput { entry: 150_00, stop: 136_00, target: 178_00, bars };
    assert_eq!(validate_trail(&input), vec![]);
    compare(&input, 1_10, TrailRules::default())
}

#[test]
fn a_long_run_beats_the_fixed_target() {
    let c = outcome(&[(166, 149, 165), (181, 163, 180), (200, 178, 198), (222, 195, 220), (221, 200, 204)]);
    assert_eq!((c.quick.exit, c.quick.ending), (151_50, Ending::Target));
    assert_eq!((c.fixed.exit, c.fixed.ending), (178_00, Ending::Target));
    assert_eq!((c.trail_distance, c.average_swing), (14_00, 21_00));
    // Breakeven after 165, then 14 below the best close: 166, 184, 206.
    assert_eq!(c.trailing.stops, vec![136_00, 151_10, 166_00, 184_00, 206_00]);
    assert_eq!((c.trailing.exit, c.trailing.ending), (206_00, Ending::RaisedStop));
    // Four times the first risk above 150. Here the far target sells just before the trail would.
    assert_eq!((c.both.exit, c.both.ending), (206_00, Ending::Target));
    assert_eq!(c.both.stops.len(), 4);
}

#[test]
fn the_far_target_catches_a_spike_that_fades() {
    let c = outcome(&[(166, 149, 165), (181, 163, 180), (208, 178, 182), (184, 160, 163)]);
    assert_eq!((c.trailing.exit, c.trailing.ending), (168_00, Ending::RaisedStop));
    assert_eq!((c.both.exit, c.both.ending), (206_00, Ending::Target));
}

#[test]
fn a_turn_at_the_target_costs_the_trail_money() {
    let c = outcome(&[(166, 149, 165), (179, 163, 178), (179, 160, 162)]);
    assert_eq!(c.fixed.exit, 178_00);
    assert_eq!((c.trailing.exit, c.trailing.ending), (164_00, Ending::RaisedStop));
}

#[test]
fn a_losing_trade_ends_the_same_way() {
    let c = outcome(&[(152, 144, 145), (147, 135, 137)]);
    assert_eq!(c.fixed, c.trailing);
    assert_eq!((c.fixed.exit, c.fixed.ending), (136_00, Ending::Stop));
}

#[test]
fn the_stop_is_checked_before_the_target_in_one_candle() {
    let c = outcome(&[(180, 135, 170)]);
    assert_eq!(c.fixed.exit, 136_00);
}

#[test]
fn a_jump_past_the_stop_uses_the_worst_price() {
    let c = outcome(&[(130, 120, 125)]);
    assert_eq!(c.trailing.exit, 120_00);
}

#[test]
fn four_candles_without_profit_ends_both() {
    let c = outcome(&[(151, 145, 148), (152, 146, 150), (151, 145, 147), (150, 144, 149), (200, 149, 200)]);
    assert_eq!((c.fixed.exit, c.fixed.ending), (149_00, Ending::Idle));
    assert_eq!(c.trailing.ending, Ending::Idle);
}

#[test]
fn the_stop_never_moves_down() {
    // Many made-up price paths, repeatable because the generator has a fixed seed.
    let mut seed = 7u64;
    let mut next = |spread: i64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as i64 % (2 * spread + 1) - spread
    };
    for _ in 0..500 {
        let mut price = 150;
        let bars: Vec<_> = (0..40)
            .map(|_| {
                let open = price;
                price = (price + next(12) + 1).max(5);
                (open.max(price) + 2, open.min(price) - 2, price)
            })
            .collect();
        let path = outcome(&bars).trailing;
        assert!(path.stops.windows(2).all(|w| w[0] <= w[1]), "{:?}", path.stops);
        assert!(path.stops.iter().all(|s| s % 5 == 0));
        assert!(path.stops.iter().skip(1).zip(&bars).all(|(s, b)| *s < b.2 * 100), "a stop was at or above the price");
    }
}

#[test]
fn impossible_candles_are_rejected() {
    let bar = Bar { high: 150_00, low: 140_00, close: 151_00 };
    let input = TrailInput { entry: 150_00, stop: 160_00, target: 140_00, bars: vec![bar] };
    let fields: Vec<_> = validate_trail(&input).into_iter().map(|e| e.field).collect();
    assert_eq!(fields, vec!["stop", "target", "bars"]);
}

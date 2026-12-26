use domain::*;

fn price(last: i64, oi: i64) -> OptionPrice {
    OptionPrice { last, previous_close: 100_00, oi, previous_oi: 1000 }
}

fn close(value: Option<f64>, wanted: f64, within: f64) {
    assert!((value.unwrap() - wanted).abs() < within, "{value:?} is not near {wanted}");
}

fn chain(strikes: &[StrikePrices]) -> ChainView {
    let at = |t: &str| t.parse().unwrap();
    chain_view(strikes, None, at("2026-12-29T15:30:00"), at("2027-01-05T15:30:00"))
}

/// At the money with 7 days left, 12% volatility prices each option at 172.37, with a delta of 0.503
/// and a daily decay of 12.31. These were worked out by hand from the formula.
#[test]
fn volatility_delta_and_decay_match_a_worked_example() {
    let view = chain(&[StrikePrices { strike: 26000, ce: price(172_37, 10), pe: price(172_37, 10) }]);
    assert_eq!((view.forward, view.atm), (Some(26000_00), Some(26000)));
    let (ce, pe) = (&view.strikes[0].ce, &view.strikes[0].pe);
    close(ce.volatility, 0.12, 1e-4);
    close(pe.volatility, 0.12, 1e-4);
    close(ce.delta, 0.5033, 1e-3);
    close(pe.delta, -0.4967, 1e-3);
    close(ce.daily_decay, 12_31.0, 2.0);
}

#[test]
fn a_price_that_no_volatility_explains_stays_empty() {
    // The 25,000 call is worth at least 1,000 when the forward is 26,000.
    let view = chain(&[
        StrikePrices { strike: 25000, ce: price(900_00, 10), pe: price(0, 10) },
        StrikePrices { strike: 26000, ce: price(172_37, 10), pe: price(172_37, 10) },
    ]);
    let deep = &view.strikes[0];
    assert_eq!((deep.ce.volatility, deep.ce.delta, deep.pe.volatility), (None, None, None));
}

#[test]
fn open_interest_is_read_together_with_price() {
    let kind = |last, oi| chain(&[StrikePrices { strike: 26000, ce: price(last, oi), pe: price(0, 0) }]).strikes[0].ce.buildup;
    assert_eq!(kind(120_00, 1500), Some(Buildup::LongBuildup));
    assert_eq!(kind(80_00, 1500), Some(Buildup::ShortBuildup));
    assert_eq!(kind(120_00, 500), Some(Buildup::ShortCovering));
    assert_eq!(kind(80_00, 500), Some(Buildup::LongUnwinding));
    assert_eq!(kind(100_00, 500), None);
}

#[test]
fn the_whole_chain_is_summed_up() {
    let view = chain(&[
        StrikePrices { strike: 25950, ce: price(210_00, 100), pe: price(150_00, 400) },
        StrikePrices { strike: 26000, ce: price(180_00, 200), pe: price(170_00, 300) },
        StrikePrices { strike: 26050, ce: price(150_00, 700), pe: price(190_00, 100) },
    ]);
    assert_eq!(view.forward, Some(26010_00));
    assert_eq!((view.atm, view.most_call_oi, view.most_put_oi), (Some(26000), Some(26050), Some(25950)));
    assert_eq!(view.put_call_ratio, Some(0.8));
    // Paid out: 50*300 + 100*100 = 25,000 at 25,950; 50*100 + 50*100 = 10,000 at 26,000; 100*100 + 50*200 = 20,000 at 26,050.
    assert_eq!(view.max_pain, Some(26000));
}

#[test]
fn the_atm_strike_follows_spot_like_the_rule_checker() {
    let at = |t: &str| t.parse().unwrap();
    let strikes = [
        StrikePrices { strike: 26000, ce: price(200_00, 10), pe: price(160_00, 10) },
        StrikePrices { strike: 26050, ce: price(170_00, 10), pe: price(180_00, 10) },
    ];
    let view = |spot| chain_view(&strikes, spot, at("2026-12-28T11:00:00"), at("2027-01-05T15:30:00"));
    assert_eq!((view(None).forward, view(None).atm), (Some(26040_00), Some(26050)));
    assert_eq!(view(Some(26005_00)).atm, Some(26000));
    // Halfway goes up, as it does in the rule checker.
    assert_eq!(view(Some(26025_00)).atm, Some(26050));
}

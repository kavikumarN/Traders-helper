use domain::*;

/// Entry 150, first stop 136: 1R is 14 points. Breakeven is 151.40, and the far target is 206.
fn plan(target: Option<i64>, trailing: bool) -> ExitPlan {
    ExitPlan { entry: 150_00, first_stop: 136_00, target, trailing, charges: 1_40, rules: TrailRules::default() }
}

fn now(stop: i64, best: i64, last: i64, price: i64) -> ExitNow {
    ExitNow { stop, at_target: false, best_close: Some(best), last_close: Some(last), price }
}

#[test]
fn the_stop_follows_closes_and_never_moves_down() {
    let trail = plan(None, true);
    assert_eq!(next_step(&trail, &now(136_00, 163_00, 163_00, 163_00)), Step::Hold);
    assert_eq!(next_step(&trail, &now(136_00, 164_00, 164_00, 165_00)), Step::RaiseStop(151_40));
    assert_eq!(next_step(&trail, &now(151_40, 180_00, 180_00, 181_00)), Step::RaiseStop(166_00));
    // Already higher, for example because the trader raised it by hand.
    assert_eq!(next_step(&trail, &now(170_00, 180_00, 180_00, 181_00)), Step::Hold);
    assert_eq!(next_step(&plan(None, false), &now(136_00, 180_00, 180_00, 181_00)), Step::Hold);
}

#[test]
fn a_raised_stop_stays_below_the_price() {
    let trail = plan(None, true);
    assert_eq!(next_step(&trail, &now(136_00, 180_00, 180_00, 160_00)), Step::RaiseStop(159_95));
    // Below the stop in force, the broker is already selling.
    assert_eq!(next_step(&trail, &now(151_40, 180_00, 180_00, 150_00)), Step::Hold);
}

#[test]
fn the_target_sells_and_the_stop_comes_back_if_it_does_not_fill() {
    let fixed = plan(Some(178_03), false);
    let mut state = now(136_00, 170_00, 170_00, 178_00);
    assert_eq!(next_step(&fixed, &state), Step::SellAtTarget(178_00));
    state.at_target = true;
    assert_eq!(next_step(&fixed, &state), Step::Hold);
    // A near miss can still fill, so it waits until the price is a tenth of the first risk away.
    state.price = 177_95;
    assert_eq!(next_step(&fixed, &state), Step::Hold);
    state.price = 176_60;
    assert_eq!(next_step(&fixed, &state), Step::RestoreStop(136_00));
    state.price = 130_00;
    assert_eq!(next_step(&fixed, &state), Step::RestoreStop(129_95));
    // Turning the switch off while selling at the target still brings the stop back.
    assert_eq!(next_step(&plan(None, false), &ExitNow { price: 180_00, ..state }), Step::RestoreStop(136_00));
}

#[test]
fn live_steps_and_the_simulator_agree_on_every_stop() {
    let closes = [165_00, 180_00, 172_00, 198_00, 190_00];
    let bars = closes.iter().map(|c| Bar { high: c + 1_00, low: c - 1_00, close: *c }).collect();
    let input = TrailInput { entry: 150_00, stop: 136_00, target: 178_00, bars };
    let simulated = compare(&input, 1_40, TrailRules::default()).trailing.stops;
    let mut stop = 136_00;
    let mut live = vec![];
    for (i, close) in closes.iter().enumerate() {
        live.push(stop);
        let best = *closes[..=i].iter().max().unwrap();
        if let Step::RaiseStop(raised) = next_step(&plan(None, true), &now(stop, best, *close, *close)) {
            stop = raised;
        }
    }
    assert_eq!(live, simulated);
}

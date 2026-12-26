use chrono::{NaiveDate, NaiveDateTime};
use domain::*;

fn at(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

fn settings() -> Settings {
    Settings { start_capital: 50_000_00, trial_start: day("2026-12-21"), ..Settings::default() }
}

fn day(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

/// A trade that breaks no rule: Monday 28 Dec 2026, next week's expiry, 14-point premium stop.
fn trade(id: &str, entry: &str) -> Trade {
    let entry_at = at(entry);
    let days = match chrono::Datelike::weekday(&entry_at) {
        chrono::Weekday::Mon => 8,
        chrono::Weekday::Tue => 7,
        chrono::Weekday::Wed => 6,
        chrono::Weekday::Thu => 5,
        _ => 4,
    };
    Trade {
        id: id.into(),
        version: 1,
        one_r: 1_000_00,
        void_reason: None,
        has_screenshot: false,
        input: TradeInput {
            mode: Mode::Live,
            setup: Setup::Pullback,
            side: Side::Ce,
            strike: 26_000,
            expiry: entry_at.date() + chrono::Duration::days(days),
            moneyness: Moneyness::Atm,
            lots: 1,
            lot_size: 65,
            entry_at,
            entry_premium: 150_00,
            stop_premium: Some(136_00),
            target_premium: None,
            index_entry: Some(26_000_00),
            index_stop: Some(25_972_00),
            index_target: Some(26_056_00),
            rules: [Some(true); 5],
            reason: String::new(),
            exit_at: None,
            exit_premium: None,
            exit_reason: None,
            charges: Some(0),
            notes: String::new(),
        },
    }
}

/// Closes a trade with an exact net result, using one unit so any amount is possible.
fn closed(id: &str, entry: &str, exit: &str, net: Paise) -> Trade {
    let mut t = trade(id, entry);
    t.input.lot_size = 1;
    t.input.entry_premium = 5_000_00;
    t.input.stop_premium = Some(4_990_00);
    t.input.exit_at = Some(at(exit));
    t.input.exit_premium = Some(5_000_00 + net);
    t
}

fn status(trades: &[Trade], when: &str) -> DayStatus {
    day_status(&settings(), trades, &[], at(when), None)
}

#[test]
fn a_clean_trade_breaks_nothing() {
    let t = trade("a", "2026-12-28 10:00");
    assert_eq!(rule_breaks(&settings(), std::slice::from_ref(&t), &[], &t), vec![]);
}

#[test]
fn two_buys_end_the_day_and_the_next_day_starts_fresh() {
    let trades = [
        closed("a", "2026-12-28 10:00", "2026-12-28 10:20", 300_00),
        closed("b", "2026-12-28 11:00", "2026-12-28 11:20", -200_00),
    ];
    assert_eq!(status(&trades[..1], "2026-12-28 10:30").blocks, vec![]);
    let over = status(&trades, "2026-12-28 11:30");
    assert_eq!((over.buys, over.day_net, over.blocks), (2, 100_00, vec![Block::MaxBuys]));
    assert_eq!(status(&trades, "2026-12-29 10:00").blocks, vec![]);
}

#[test]
fn day_limits_trigger_at_exactly_two_thousand() {
    for (net, expected) in [
        (1_999_99, vec![]),
        (2_000_00, vec![Block::DayProfit]),
        (-1_999_99, vec![]),
        (-2_000_00, vec![Block::DayLoss]),
    ] {
        let trades = [closed("a", "2026-12-28 10:00", "2026-12-28 10:20", net)];
        assert_eq!(status(&trades, "2026-12-28 10:30").blocks, expected, "net {net}");
    }
}

#[test]
fn week_stops_at_minus_four_r_and_resets_on_monday() {
    let trades: Vec<Trade> = (28..=31)
        .map(|d| closed(&d.to_string(), &format!("2026-12-{d} 10:00"), &format!("2026-12-{d} 10:20"), -1_000_00))
        .collect();
    assert_eq!(status(&trades[..3], "2026-12-31 09:50").blocks, vec![]);
    assert!(status(&trades, "2027-01-01 10:00").blocks.contains(&Block::WeekLoss));
    assert!(!status(&trades, "2027-01-04 10:00").blocks.contains(&Block::WeekLoss));
}

#[test]
fn paper_and_void_trades_do_not_count() {
    let mut paper = closed("a", "2026-12-28 10:00", "2026-12-28 10:20", -2_500_00);
    paper.input.mode = Mode::Paper;
    let mut void = closed("b", "2026-12-28 11:00", "2026-12-28 11:20", -2_500_00);
    void.void_reason = Some("typed twice".into());
    let s = status(&[paper, void], "2026-12-28 12:00");
    assert_eq!((s.buys, s.day_net, s.blocks), (0, 0, vec![]));
}

#[test]
fn an_open_trade_blocks_another() {
    assert_eq!(status(&[trade("a", "2026-12-28 10:00")], "2026-12-28 10:30").blocks, vec![Block::OpenTrade]);
}

fn account(net: Paise, flows: &[CashFlow]) -> Account {
    let trades = [closed("a", "2026-12-28 10:00", "2026-12-28 10:20", net)];
    account_at(&settings(), &trades, flows, at("2027-01-29 10:00"))
}

#[test]
fn drawdown_cuts_risk_then_stops_live_trading() {
    assert_eq!(account(-4_999_00, &[]).stage, Stage::Normal);
    let reduced = account(-5_000_00, &[]);
    assert_eq!((reduced.stage, reduced.risk_limit), (Stage::ReducedRisk, 675_00));
    assert_eq!(account(-10_000_00, &[]).stage, Stage::PaperOnly);
}

#[test]
fn a_deposit_does_not_hide_a_drawdown() {
    let deposit = CashFlow { id: "d".into(), date: day("2027-01-04"), amount: 7_000_00, note: String::new() };
    let a = account(-11_500_00, &[deposit]);
    assert_eq!((a.equity, a.peak), (45_500_00, 57_000_00));
    assert_eq!(a.stage, Stage::PaperOnly);
}

#[test]
fn drawdown_is_measured_from_the_peak() {
    let trades = [
        closed("a", "2026-12-28 10:00", "2026-12-28 10:20", 10_000_00),
        closed("b", "2026-12-29 10:00", "2026-12-29 10:20", -6_000_00),
    ];
    let a = account_at(&settings(), &trades, &[], at("2026-12-30 10:00"));
    assert_eq!((a.equity, a.peak, a.stage), (54_000_00, 60_000_00, Stage::ReducedRisk));
}

#[test]
fn largest_stop_covers_charges_and_respects_the_rule_cap() {
    let s = settings();
    let atm = largest_stop(&s, 1_000_00, 1, Moneyness::Atm).unwrap();
    assert_eq!((atm.premium_stop, atm.index_stop, atm.capped_by_rule), (14_00, 28_00, false));
    let itm = largest_stop(&s, 1_000_00, 1, Moneyness::Itm1).unwrap();
    assert_eq!((itm.index_stop, itm.capped_by_rule), (23_33, false));
    let without = Settings { risk_includes_charges: false, ..s };
    let atm = largest_stop(&without, 1_000_00, 1, Moneyness::Atm).unwrap();
    assert_eq!((atm.index_stop, atm.capped_by_rule), (30_00, true));
}

#[test]
fn estimated_charges_follow_the_size_of_the_trade() {
    // Worked out by hand from Alice Blue's price list, for one lot at 150 and at 250 to 278.
    assert_eq!(estimated_charges(65, 150_00, 150_00), 70_21);
    assert_eq!(estimated_charges(65, 250_00, 278_00), 89_02);
    let s = settings();
    // The setting is the least assumed, and 22 lots cost far more than one.
    assert_eq!(s.charges(65, 150_00, 150_00), 90_00);
    assert!(s.charges(65 * 22, 150_00, 150_00) > 500_00);
}

#[test]
fn a_trade_with_missing_answers_does_not_count_as_clean() {
    let mut done = closed("a", "2026-12-28 10:00", "2026-12-28 10:20", 100_00);
    let clean = |t: &Trade| trial_summary(&settings(), std::slice::from_ref(t), &[]).clean;
    assert_eq!(clean(&done), 1);
    done.input.rules[3] = None;
    assert_eq!(clean(&done), 0);
}

#[test]
fn the_report_splits_results_and_measures_the_worst_fall() {
    let mut trades = vec![
        closed("a", "2026-12-28 10:00", "2026-12-28 10:20", 1_500_00),
        closed("b", "2026-12-28 11:00", "2026-12-28 11:20", -800_00),
        closed("c", "2026-12-29 13:40", "2026-12-29 14:00", -700_00),
        closed("d", "2026-12-30 10:00", "2026-12-30 10:20", 400_00),
        closed("paper", "2026-12-30 10:30", "2026-12-30 10:50", 9_000_00),
        closed("before", "2026-12-18 10:00", "2026-12-18 10:20", 9_000_00),
    ];
    trades[1].input.side = Side::Pe;
    (trades[1].input.index_stop, trades[1].input.index_target) = (Some(26_028_00), Some(25_944_00));
    trades[2].input.moneyness = Moneyness::Other;
    trades[3].input.rules[0] = None;
    trades[4].input.mode = Mode::Paper;
    let sweeps = [("a".to_owned(), true), ("b".to_owned(), false)].into();
    let out = report(&settings(), &trades, &[], &sweeps);
    let of = |name| {
        let g = out.groups.iter().find(|g| g.name == name).unwrap();
        (g.trades, g.wins, g.net)
    };
    assert_eq!(of(GroupName::All), (4, 2, 400_00));
    assert_eq!((of(GroupName::Pe), of(GroupName::Afternoon)), ((1, 0, -800_00), (1, 0, -700_00)));
    assert_eq!((of(GroupName::FollowedRules), of(GroupName::BrokeRule)), ((2, 1, 700_00), (1, 0, -700_00)));
    assert_eq!((of(GroupName::WithSweep), of(GroupName::WithoutSweep)), ((1, 1, 1_500_00), (1, 0, -800_00)));
    assert_eq!((of(GroupName::Paper), out.not_noted), ((1, 1, 9_000_00), 1));
    assert_eq!(out.worst_fall, 1_500_00);
    assert_eq!(out.broken, [Broken { rule: Break::WrongStrike, trades: 1, net: -700_00 }]);
    let all = &out.groups[0];
    assert_eq!((all.average_win, all.average_loss), (Some(950_00), Some(-750_00)));
}

fn breaks_of(change: impl Fn(&mut Trade)) -> Vec<Break> {
    let mut t = trade("a", "2026-12-28 10:00");
    change(&mut t);
    rule_breaks(&settings(), &[t.clone()], &[], &t)
}

#[test]
fn each_broken_rule_is_reported() {
    use Break::*;
    assert_eq!(breaks_of(|t| t.input.stop_premium = None), vec![NoStop]);
    assert_eq!(breaks_of(|t| t.input.stop_premium = Some(135_00)), vec![RiskTooHigh]);
    assert_eq!(breaks_of(|t| t.input.moneyness = Moneyness::Other), vec![WrongStrike]);
    assert_eq!(breaks_of(|t| t.input.lots = 3), vec![TooManyLots, RiskTooHigh]);
    assert_eq!(breaks_of(|t| t.input.index_target = Some(26_055_00)), vec![TargetTooClose]);
    assert_eq!(breaks_of(|t| t.input.rules[3] = Some(false)), vec![EntryRulesNotMet]);
    assert_eq!(breaks_of(|t| t.input.rules[3] = None), vec![]);
    assert_eq!(breaks_of(|t| t.input.entry_at = at("2026-12-28 12:01")), vec![OutsideWindow]);
    assert_eq!(breaks_of(|t| t.input.expiry = day("2026-12-29")), vec![WrongExpiry]);
    assert_eq!(breaks_of(|t| t.input.setup = Setup::OpeningRange), vec![PaperOnlySetup]);
    assert_eq!(
        breaks_of(|t| {
            t.input.exit_at = Some(at("2026-12-28 15:11"));
            t.input.exit_premium = Some(150_00);
        }),
        vec![ExitedLate]
    );
}

#[test]
fn index_stop_rule_works_for_puts() {
    let put = |stop: Paise| {
        breaks_of(|t| {
            t.input.side = Side::Pe;
            t.input.index_stop = Some(26_000_00 + stop);
            t.input.index_target = Some(25_900_00);
        })
    };
    assert_eq!(put(30_00), vec![]);
    assert_eq!(put(30_05), vec![Break::IndexStopTooWide]);
}

#[test]
fn tuesday_current_week_depends_on_the_setting() {
    let allowed = Settings { tuesday_current_week: true, ..settings() };
    for (entry, settings, ok) in [
        ("2026-12-29 10:00", settings(), false),
        ("2026-12-29 10:59", allowed.clone(), true),
        ("2026-12-29 11:00", allowed, false),
    ] {
        let mut t = trade("a", entry);
        t.input.expiry = day("2026-12-29");
        assert_eq!(rule_breaks(&settings, &[t.clone()], &[], &t).is_empty(), ok, "{entry}");
    }
}

#[test]
fn a_third_buy_is_flagged_but_the_first_two_are_not() {
    let trades = [
        closed("a", "2026-12-28 10:00", "2026-12-28 10:20", 100_00),
        closed("b", "2026-12-28 10:30", "2026-12-28 10:50", 100_00),
        closed("c", "2026-12-28 11:00", "2026-12-28 11:20", 100_00),
    ];
    let flagged: Vec<_> = trades.iter().map(|t| rule_breaks(&settings(), &trades, &[], t)).collect();
    assert_eq!(flagged, vec![vec![], vec![], vec![Break::TooManyBuys]]);
}

#[test]
fn averaging_down_is_flagged() {
    let trades = [trade("a", "2026-12-28 10:00"), trade("b", "2026-12-28 10:05")];
    assert_eq!(rule_breaks(&settings(), &trades, &[], &trades[1]), vec![Break::AddedToOpenTrade]);
}

#[test]
fn impossible_entries_are_rejected_but_rule_breaks_are_not() {
    let now = at("2026-12-28 12:00");
    let fields = |change: &dyn Fn(&mut TradeInput)| -> Vec<&'static str> {
        let mut t = trade("a", "2026-12-28 10:00").input;
        change(&mut t);
        validate_trade(&t, now).into_iter().map(|e| e.field).collect()
    };
    assert!(fields(&|t| { t.lots = 22; t.stop_premium = None }).is_empty());
    assert_eq!(fields(&|t| t.stop_premium = Some(160_00)), vec!["stop_premium"]);
    assert_eq!(fields(&|t| t.side = Side::Pe), vec!["index_stop", "index_target"]);
    assert_eq!(fields(&|t| t.entry_at = at("2026-12-28 13:00")), vec!["entry_at"]);
    assert_eq!(fields(&|t| t.exit_at = Some(at("2026-12-28 11:00"))), vec!["exit_premium"]);
}

#[test]
fn defaults_are_valid() {
    assert_eq!(validate_settings(&Settings::default()), vec![]);
}

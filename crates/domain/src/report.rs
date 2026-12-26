//! Results split into groups, so that the trader can see what works and what doesn't.

use std::collections::HashMap;

use chrono::NaiveTime;
use serde::Serialize;

use crate::{Break, CashFlow, Mode, Paise, Settings, Side, Trade, fully_noted, rule_breaks};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupName {
    All,
    Ce,
    Pe,
    Morning,
    Afternoon,
    FollowedRules,
    BrokeRule,
    /// A liquidity sweep pointed the same way in the half hour before entry.
    WithSweep,
    WithoutSweep,
    Paper,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    pub name: GroupName,
    pub trades: i64,
    pub wins: i64,
    pub net: Paise,
    pub average_win: Option<Paise>,
    /// As a negative amount.
    pub average_loss: Option<Paise>,
    pub average_r: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Broken {
    pub rule: Break,
    pub trades: i64,
    pub net: Paise,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub groups: Vec<Group>,
    pub broken: Vec<Broken>,
    /// The deepest fall from a high point, adding up results in the order trades closed.
    pub worst_fall: Paise,
    pub charges: Paise,
    /// Closed trades whose real charges haven't been entered.
    pub charges_estimated: i64,
    /// Closed trades with too little recorded to say whether the rules were followed.
    pub not_noted: i64,
}

fn group(name: GroupName, trades: &[&Trade], settings: &Settings) -> Group {
    let nets: Vec<Paise> = trades.iter().filter_map(|t| t.net(settings)).collect();
    let average = |part: Vec<Paise>| (!part.is_empty()).then(|| part.iter().sum::<Paise>() / part.len() as i64);
    let total_r: f64 = trades.iter().filter_map(|t| t.result_r(settings)).sum();
    Group {
        name,
        trades: nets.len() as i64,
        wins: nets.iter().filter(|n| **n > 0).count() as i64,
        net: nets.iter().sum(),
        average_win: average(nets.iter().copied().filter(|n| *n > 0).collect()),
        average_loss: average(nets.iter().copied().filter(|n| *n <= 0).collect()),
        average_r: (!nets.is_empty()).then(|| total_r / nets.len() as f64),
    }
}

/// Closed trades since the trial began. `sweeps` says, by trade id, whether a sweep supported the
/// entry, and leaves out trades for which that isn't known.
pub fn report(settings: &Settings, trades: &[Trade], flows: &[CashFlow], sweeps: &HashMap<String, bool>) -> Report {
    let closed = |mode: Mode| -> Vec<&Trade> {
        let counts = |t: &&Trade| {
            t.input.mode == mode
                && t.void_reason.is_none()
                && !t.is_open()
                && t.input.entry_at.date() >= settings.trial_start
        };
        trades.iter().filter(counts).collect()
    };
    let mut live = closed(Mode::Live);
    live.sort_by_key(|t| (t.input.exit_at, t.input.entry_at));
    let breaks: Vec<Vec<Break>> = live.iter().map(|t| rule_breaks(settings, trades, flows, t)).collect();

    let noon = NaiveTime::from_hms_opt(12, 30, 0).expect("valid time");
    let pick = |name, keep: &dyn Fn(usize, &Trade) -> bool| {
        let part: Vec<&Trade> = live.iter().enumerate().filter(|(i, t)| keep(*i, t)).map(|(_, t)| *t).collect();
        group(name, &part, settings)
    };
    let sweep = |t: &Trade| sweeps.get(&t.id).copied();
    let groups = vec![
        pick(GroupName::All, &|_, _| true),
        pick(GroupName::Ce, &|_, t| t.input.side == Side::Ce),
        pick(GroupName::Pe, &|_, t| t.input.side == Side::Pe),
        pick(GroupName::Morning, &|_, t| t.input.entry_at.time() < noon),
        pick(GroupName::Afternoon, &|_, t| t.input.entry_at.time() >= noon),
        pick(GroupName::FollowedRules, &|i, t| breaks[i].is_empty() && fully_noted(&t.input)),
        pick(GroupName::BrokeRule, &|i, _| !breaks[i].is_empty()),
        pick(GroupName::WithSweep, &|_, t| sweep(t) == Some(true)),
        pick(GroupName::WithoutSweep, &|_, t| sweep(t) == Some(false)),
        group(GroupName::Paper, &closed(Mode::Paper), settings),
    ];

    let mut broken: Vec<Broken> = Vec::new();
    for (trade, rules) in live.iter().zip(&breaks) {
        let net = trade.net(settings).unwrap_or_default();
        for rule in rules {
            match broken.iter_mut().find(|b| b.rule == *rule) {
                Some(b) => (b.trades, b.net) = (b.trades + 1, b.net + net),
                None => broken.push(Broken { rule: *rule, trades: 1, net }),
            }
        }
    }
    broken.sort_by_key(|b| (-b.trades, b.net));

    let (mut total, mut peak, mut worst_fall) = (0, 0, 0);
    let mut charges = 0;
    for trade in &live {
        let net = trade.net(settings).unwrap_or_default();
        let gross = trade.gross().unwrap_or_default();
        charges += gross - net;
        total += net;
        peak = peak.max(total);
        worst_fall = worst_fall.max(peak - total);
    }
    Report {
        groups,
        broken,
        worst_fall,
        charges,
        charges_estimated: live.iter().filter(|t| t.input.charges.is_none()).count() as i64,
        not_noted: live.iter().zip(&breaks).filter(|(t, b)| b.is_empty() && !fully_noted(&t.input)).count() as i64,
    }
}

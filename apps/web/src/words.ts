import type { Block, Break, Buildup, ExitReason, Setup } from "./api";

export const RULES = [
  "Inside the entry window",
  "EMA 9, 21 and 50 in order, and price on the right side of a sloping VWAP",
  "Pullback to EMA 21 or VWAP, then a closed candle back beyond EMA 9",
  "That candle's volume is at least the 20-bar average",
  "Index stop is 30 points or less, and the target is at least 2x the stop",
] as const;

export const SETUPS: Record<Setup, string> = {
  pullback: "Trend pullback",
  opening_range: "Setup B: opening range",
  other: "Other",
};

export const EXITS: Record<ExitReason, string> = {
  stop: "Stop hit",
  index_close: "5-minute close beyond index stop",
  four_candles: "4 candles without profit",
  target: "Target hit",
  time_exit: "15:10 exit",
  manual: "Closed by choice",
};

export const BUILDUPS: Record<Buildup, string> = {
  long_buildup: "Long buildup",
  short_buildup: "Short buildup",
  short_covering: "Short covering",
  long_unwinding: "Long unwinding",
};

export const BREAKS: Record<Break, string> = {
  no_stop: "No stop set",
  too_many_lots: "Too many lots",
  risk_too_high: "Risk above the limit",
  index_stop_too_wide: "Index stop too wide",
  target_too_close: "Target under 2x the stop",
  entry_rules_not_met: "Entry rules not all met",
  outside_window: "Outside entry hours",
  wrong_expiry: "Wrong expiry week",
  wrong_strike: "Not ATM or 1 strike ITM",
  paper_only_setup: "Setup B taken live",
  exited_late: "Held past 15:10",
  during_paper_only: "Live during paper-only",
  after_week_loss: "After the weekly stop",
  after_day_loss: "After the daily loss limit",
  after_day_profit: "After the daily profit limit",
  too_many_buys: "Over the daily buy limit",
  added_to_open_trade: "Entered with a trade open",
};

export const BLOCKS: Record<Block, { title: string; detail: string }> = {
  paper_only: { title: "Paper trades only", detail: "Your drawdown has reached the paper-only level." },
  week_loss: { title: "Week over", detail: "You have reached your weekly loss limit. Live trading resumes on Monday." },
  day_loss: { title: "Day over", detail: "You have reached your daily loss limit." },
  day_profit: { title: "Day over", detail: "You have booked your daily profit limit." },
  max_buys: { title: "Day over", detail: "You have used all your buys for today." },
  open_trade: { title: "Trade open", detail: "Manage this trade. Never add to it." },
};

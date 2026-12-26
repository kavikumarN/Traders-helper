/** Money and prices are whole paise. Times are India wall-clock text without a time zone. */

export type Mode = "live" | "paper";
export type Setup = "pullback" | "opening_range" | "other";
export type Side = "CE" | "PE";
export type Moneyness = "atm" | "itm1" | "other";
export type ExitReason = "stop" | "index_close" | "four_candles" | "target" | "time_exit" | "manual";
export type Answer = boolean | null;
export type Block = "paper_only" | "week_loss" | "day_loss" | "day_profit" | "max_buys" | "open_trade";
export type Break =
  | "no_stop"
  | "too_many_lots"
  | "risk_too_high"
  | "index_stop_too_wide"
  | "target_too_close"
  | "entry_rules_not_met"
  | "outside_window"
  | "wrong_expiry" | "wrong_strike"
  | "paper_only_setup"
  | "exited_late"
  | "during_paper_only"
  | "after_week_loss"
  | "after_day_loss"
  | "after_day_profit"
  | "too_many_buys"
  | "added_to_open_trade";

export interface TradeInput {
  mode: Mode;
  setup: Setup;
  side: Side;
  strike: number;
  expiry: string;
  moneyness: Moneyness;
  lots: number;
  lot_size: number;
  entry_at: string;
  entry_premium: number;
  stop_premium: number | null;
  target_premium: number | null;
  index_entry: number | null;
  index_stop: number | null;
  index_target: number | null;
  rules: [Answer, Answer, Answer, Answer, Answer];
  reason: string;
  exit_at: string | null;
  exit_premium: number | null;
  exit_reason: ExitReason | null;
  charges: number | null;
  notes: string;
}

export interface Trade extends TradeInput {
  id: string;
  version: number;
  one_r: number;
  void_reason: string | null;
  has_screenshot: boolean;
  planned_risk: number | null;
  net: number | null;
  result_r: number | null;
  breaks: Break[];
}

export interface StopSize {
  quantity: number;
  premium_stop: number;
  index_stop: number;
  capped_by_rule: boolean;
}

export interface Dashboard {
  now: string;
  in_entry_window: boolean;
  day: { buys: number; day_net: number; week_r: number; blocks: Block[] };
  account: {
    equity: number;
    peak: number;
    drawdown_pct: number;
    stage: "normal" | "reduced_risk" | "paper_only";
    risk_limit: number;
  };
  trial: {
    taken: number;
    closed: number;
    planned: number;
    wins: number;
    net: number;
    average_r: number | null;
    clean: number;
  };
  stop_atm: StopSize | null;
  stop_itm1: StopSize | null;
  open_trades: Trade[];
}

export interface Settings {
  start_capital: number;
  trial_start: string;
  trial_trades: number;
  lot_size: number;
  max_lots: number;
  max_risk: number;
  risk_includes_charges: boolean;
  charges_allowance: number;
  max_buys_per_day: number;
  day_profit_limit: number;
  day_loss_limit: number;
  week_loss_limit_r: number;
  drawdown_reduce_pct: number;
  drawdown_paper_pct: number;
  reduced_risk_pct: number;
  max_index_stop: number;
  min_reward_ratio: number;
  delta_atm: number;
  delta_itm1: number;
  tuesday_current_week: boolean;
}

export interface SettingsDoc {
  version: number;
  values: Settings;
}

export interface AliceBlue {
  app_code: string | null;
  client_id: string | null;
  problem: string | null;
  feed: {
    market_open: boolean;
    last_candle: string | null;
    stale: boolean;
    behind: string[];
    option_minutes_today: number;
    lot_size: number | null;
    checked_at: string | null;
    problem: string | null;
  };
}

export interface CashFlow {
  id: string;
  date: string;
  amount: number;
  note: string;
}

export interface TrailBar {
  high: number;
  low: number;
  close: number;
}

export interface TrailPath {
  stops: number[];
  exit: number;
  ending: "stop" | "raised_stop" | "target" | "idle" | "still_open";
}

export interface TrailResult {
  quantity: number;
  trail_distance: number;
  average_swing: number;
  quick: TrailPath;
  fixed: TrailPath;
  trailing: TrailPath;
  both: TrailPath;
  quick_net: number;
  fixed_net: number;
  trailing_net: number;
  both_net: number;
}

export class ApiError extends Error {
  constructor(
    message: string,
    readonly fields: Record<string, string>,
  ) {
    super(message);
  }
}

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  const file = body instanceof Blob;
  let response: Response;
  try {
    response = await fetch(`/api${path}`, {
      method,
      headers: body === undefined || file ? {} : { "content-type": "application/json" },
      body: file ? body : JSON.stringify(body),
    });
  } catch {
    throw new ApiError("Can't reach the app's server. Check that it's still running.", {});
  }
  const text = await response.text();
  if (!response.ok) {
    let message = `The server refused the request (${response.status}).`;
    const fields: Record<string, string> = {};
    try {
      const problem = JSON.parse(text) as { message: string; fields?: { field: string; message: string }[] };
      message = problem.message;
      for (const f of problem.fields ?? []) fields[f.field] ??= f.message;
    } catch {
      // Not one of this server's own errors, so the status is all there is to show.
    }
    throw new ApiError(message, fields);
  }
  return (text ? JSON.parse(text) : undefined) as T;
}

export const api = {
  dashboard: () => request<Dashboard>("GET", "/dashboard"),
  trades: () => request<Trade[]>("GET", "/trades"),
  createTrade: (id: string, input: TradeInput) => request<Trade>("POST", "/trades", { id, ...input }),
  updateTrade: (id: string, version: number, input: TradeInput) =>
    request<Trade>("PUT", `/trades/${id}`, { version, ...input }),
  voidTrade: (id: string, version: number, reason: string) =>
    request<void>("POST", `/trades/${id}/void`, { version, reason }),
  saveScreenshot: (id: string, file: File) => request<void>("PUT", `/trades/${id}/screenshot`, file),
  exits: () => request<ExitsView>("GET", "/exits"),
  saveSwitches: (switches: Switches) => request<void>("PUT", "/exits/switches", switches),
  simulateTrail: (input: { entry: number; stop: number; target: number; bars: TrailBar[] }) =>
    request<TrailResult>("POST", "/trail", input),
  settings: () => request<SettingsDoc>("GET", "/settings"),
  saveSettings: (doc: SettingsDoc) => request<SettingsDoc>("PUT", "/settings", doc),
  aliceBlue: () => request<AliceBlue>("GET", "/alice-blue"),
  saveAliceBlue: (app_code: string, api_secret: string) => request<void>("PUT", "/alice-blue", { app_code, api_secret }),
  forgetAliceBlue: () => request<void>("DELETE", "/alice-blue"),
  cashFlows: () => request<CashFlow[]>("GET", "/cash-flows"),
  addCashFlow: (flow: CashFlow) => request<void>("POST", "/cash-flows", flow),
  deleteCashFlow: (id: string) => request<void>("DELETE", `/cash-flows/${id}`),
};

/** Anything other than live prices must be labelled wherever it's shown. */
export type Source = "sample" | "live";
export type Interval = "5m" | "1d";

export type IndexName = "NIFTY" | "BANKNIFTY";

export interface Quotes {
  source: Source;
  /** The factsheet date that the index weights come from. */
  weights_from: string;
  indices: { index: IndexName; last: number; previous_close: number }[];
  quotes: Quote[];
}

export interface Quote {
  symbol: string;
  name: string;
  /** How much this stock has moved each index it is a heavyweight of. Points are in paise. */
  parts: { index: IndexName; weight: number; points: number | null }[];
  time: string;
  last: number;
  previous_close: number;
  open: number;
  high: number;
  low: number;
  volume: number;
  vwap: number | null;
  year_high: number | null;
  year_low: number | null;
}

export interface Candle {
  time: string;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
}

export type Line = (number | null)[];

export interface Chart {
  source: Source;
  candles: Candle[];
  ema9: Line;
  ema21: Line;
  ema50: Line;
  vwap: Line | null;
}

export interface Answers {
  ce_trend: boolean;
  pe_trend: boolean;
  busy: boolean;
}

export interface ChartMatch {
  days: number;
  needed_days: number;
  compared: number;
  agreed: number;
  passed: boolean;
}

export interface Nifty extends Chart {
  forming: Candle | null;
  average_volume: Line;
  answers: (Answers | null)[];
  checks: Record<string, boolean>;
  match: ChartMatch;
}

export interface SideCheck {
  side: Side;
  rules: [Answer, Answer, Answer, Answer, Answer];
  index_stop: number | null;
  stop_points: number | null;
  target: number | null;
  target_points: number | null;
}

export interface Levels {
  resistance: number | null;
  support: number | null;
}

export interface MarketEvent {
  id: string;
  at: string;
  name: string;
}

export type WaitReason =
  | { why: "sample" | "chart_not_matched" | "data_stale" | "market_closed" | "no_expiry" | "no_setup" | "settings_needed" }
  | { why: "lot_size"; settings: number; broker: number }
  | { why: "blocked"; block: Block }
  | { why: "event"; name: string; at: string };

export interface Signal {
  side: Side;
  time: string;
  trigger: number;
  enter_before: string;
  index_stop: number;
  target: number;
  skip_beyond: number;
  strikes: { strike: number; moneyness: "atm" | "itm1"; premium_stop: number }[];
  expiry: string | null;
}

export interface SignalView {
  source: Source;
  decision: "buy_ce" | "buy_pe" | "wait";
  reasons: WaitReason[];
  signal: Signal | null;
  candle: Candle | null;
  sides: SideCheck[];
  early: Side[];
  levels: Levels;
  events: MarketEvent[];
  exits: Record<string, ExitReason[]>;
  match: ChartMatch;
}

export interface Replay {
  source: Source;
  candles: number;
  levels: Levels;
  rows: { time: string; close: number; side: SideCheck }[];
}

export interface Switches {
  target: boolean;
  trailing: boolean;
}

export interface ExitsView {
  connected: boolean;
  switches: Switches;
  trades: { trade_id: string; at: string; price: number | null; message: string; needs_you: boolean }[];
  log: { trade_id: string; at: string; real: boolean; message: string }[];
}

export type GroupName =
  | "all" | "ce" | "pe" | "morning" | "afternoon" | "followed_rules" | "broke_rule" | "with_sweep" | "without_sweep"
  | "paper";

export interface ReviewGroup {
  name: GroupName;
  trades: number;
  wins: number;
  net: number;
  average_win: number | null;
  average_loss: number | null;
  average_r: number | null;
}

export type RuleVerdict = "keep" | "change" | "stop";

export interface Review {
  groups: ReviewGroup[];
  broken: { rule: Break; trades: number; net: number }[];
  worst_fall: number;
  charges: number;
  charges_estimated: number;
  not_noted: number;
  decisions: { rule: string; decision: RuleVerdict; note: string; at: string }[];
}

export type Buildup = "long_buildup" | "short_buildup" | "short_covering" | "long_unwinding";

export interface OptionView {
  last: number;
  change: number | null;
  oi: number;
  oi_change: number;
  buildup: Buildup | null;
  volatility: number | null;
  delta: number | null;
  daily_decay: number | null;
}

export interface OptionChain {
  as_of: string;
  expiries: string[];
  expiry: string;
  expiry_ok: boolean;
  lot_size: number;
  delta_atm: number;
  delta_itm1: number;
  forward: number | null;
  atm: number | null;
  strikes: { strike: number; ce: OptionView; pe: OptionView }[];
  put_call_ratio: number | null;
  max_pain: number | null;
  most_call_oi: number | null;
  most_put_oi: number | null;
}

export type Direction = "up" | "down";

export interface SmcMark {
  kind: "equal_levels" | "sweep" | "break_of_structure" | "change_of_character" | "order_block" | "fair_value_gap";
  /** Only on sweeps. */
  level?: "swing" | "equal" | "previous_day";
  direction: Direction;
  from: string;
  confirmed: string;
  low: number;
  high: number;
}

export interface Smc extends Chart {
  trend: Direction | null;
  swing_high: number | null;
  swing_low: number | null;
  last: number | null;
  marks: (SmcMark & { unused: boolean })[];
  forming: SmcMark[];
}

export interface MatchImport {
  compared: number;
  agreed: number;
  differences: {
    time: string;
    ours: Answers;
    theirs: Answers;
    our_close: number;
    their_close: number;
    our_vwap: number | null;
    their_vwap: number | null;
    our_volume: number;
    their_volume: number;
  }[];
  match: ChartMatch;
}

export interface News {
  articles: { title: string; url: string; site: string; seen_at: string }[];
  fetched_at: string;
  stale: boolean;
}

const stock = (symbol: string) => `/stocks/${encodeURIComponent(symbol)}`;

export const market = {
  signal: () => request<SignalView>("GET", "/signal"),
  saveLevels: (levels: Levels) => request<void>("PUT", "/signal/levels", levels),
  replay: (day: string) => request<Replay>("GET", `/signal/replay?day=${day}`),
  addEvent: (event: MarketEvent) => request<void>("POST", "/events", event),
  deleteEvent: (id: string) => request<void>("DELETE", `/events/${id}`),
  review: () => request<Review>("GET", "/review"),
  decide: (rule: string, decision: RuleVerdict, note: string) =>
    request<void>("PUT", `/review/${rule}`, { decision, note }),
  smc: (minutes: string) => request<Smc>("GET", `/smc?minutes=${minutes}`),
  options: (expiry?: string) => request<OptionChain>("GET", `/options${expiry ? `?expiry=${expiry}` : ""}`),
  nifty: () => request<Nifty>("GET", "/nifty"),
  saveCheck: (time: string, agrees: boolean) => request<ChartMatch>("POST", "/nifty/checks", { time, agrees }),
  clearChecks: () => request<ChartMatch>("DELETE", "/nifty/checks"),
  importChart: (file: File) => request<MatchImport>("POST", "/nifty/import", file),
  quotes: () => request<Quotes>("GET", "/stocks"),
  chart: (symbol: string, interval: Interval) => request<Chart>("GET", `${stock(symbol)}/chart?interval=${interval}`),
  news: (symbol: string) => request<News>("GET", `${stock(symbol)}/news`),
};

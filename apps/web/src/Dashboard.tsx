import { type Dashboard as Data, type StopSize, type Trade, api } from "./api";
import { dateTime, inR, pointsDown, price, rupees, signedRupees } from "./format";
import { ExitsLine } from "./LiveExits";
import { RuleChecker } from "./RuleChecker";
import { Problem, tone, useLoad } from "./ui";
import { BLOCKS } from "./words";

type Limits = { max_buys_per_day: number; day_profit_limit: number; day_loss_limit: number; week_loss_limit_r: number };

const load = async () => {
  const [data, settings] = await Promise.all([api.dashboard(), api.settings()]);
  // Version 1 is the untouched starting copy, whose capital is only a placeholder.
  return { data, limits: settings.values as Limits, needsSetup: settings.version === 1 };
};

export function Dashboard(props: { onLog: () => void; onOpen: (trade: Trade) => void }) {
  const { data: loaded, error } = useLoad(load, 15_000);
  if (!loaded) return error ? <Problem>{error}</Problem> : <p className="muted">Loading…</p>;
  const { data, limits, needsSetup } = loaded;
  const { day, account, trial } = data;
  const buysLeft = Math.max(0, limits.max_buys_per_day - day.buys);

  return (
    <>
      <Problem>{error && `${error} The figures below may be out of date.`}</Problem>
      {needsSetup && (
        <p className="notice">
          Set your start capital and trial start in Settings first. The account and drawdown figures use placeholders until
          then.
        </p>
      )}
      <Verdict data={data} onLog={props.onLog} />
      <ExitsLine />
      <RuleChecker openTrades={data.open_trades} />

      {data.open_trades.length > 0 && (
        <section>
          <h2>Open trades</h2>
          {data.open_trades.map((t) => (
            <OpenTrade key={t.id} trade={t} onOpen={() => props.onOpen(t)} />
          ))}
        </section>
      )}

      <section>
        <h2>Today and this week</h2>
        <div className="cards">
          <div className="card">
            <h3>Buys left today</h3>
            <p className="figure">{buysLeft}</p>
            <p className="muted">{day.buys} of {limits.max_buys_per_day} used</p>
          </div>
          <Range
            title="Booked today"
            value={day.day_net}
            low={-limits.day_loss_limit}
            high={limits.day_profit_limit}
            show={signedRupees}
          />
          <Range title="This week" value={day.week_r} low={-limits.week_loss_limit_r} show={inR} />
          <div className="card">
            <h3>Account</h3>
            <p className="figure">{rupees(account.equity)}</p>
            <p className="muted">
              {account.drawdown_pct < 0.05
                ? "At its highest point"
                : `${account.drawdown_pct.toFixed(1)}% below its peak of ${rupees(account.peak)}`}
            </p>
          </div>
        </div>
      </section>

      <section>
        <h2>Largest stop for the next trade</h2>
        <p className="muted">
          One lot, risking at most {rupees(account.risk_limit)}
          {account.stage === "reduced_risk" && " (reduced because of your drawdown)"}. If your chart needs a wider stop,
          wait.
        </p>
        <div className="cards">
          <Stop title="ATM" stop={data.stop_atm} />
          <Stop title="1 strike ITM" stop={data.stop_itm1} />
        </div>
      </section>

      <section>
        <h2>Trial</h2>
        <progress max={trial.planned} value={trial.closed} aria-label="Trial trades closed" />
        <p>
          {trial.closed} of {trial.planned} trades closed
          {trial.closed > 0 && (
            <>
              {" · "}
              <b className={tone(trial.net)}>{signedRupees(trial.net)}</b> after charges · average{" "}
              {inR(trial.average_r ?? 0)} · {trial.wins} won · {trial.clean} followed every rule
            </>
          )}
        </p>
        <p className="muted">This is too few trades to judge the strategy. Use the trial to judge discipline.</p>
      </section>
    </>
  );
}

function Verdict({ data, onLog }: { data: Data; onLog: () => void }) {
  const blocks = data.day.blocks;
  // An open trade needs attention now, so it leads even when the day is also over.
  const first = blocks.includes("open_trade") ? "open_trade" : blocks[0];
  const others = blocks.filter((b) => b !== first);
  const title = first ? BLOCKS[first].title : "Within your limits";
  const detail = first
    ? [first, ...others].map((b) => BLOCKS[b].detail).join(" ")
    : data.in_entry_window
      ? "Your limits allow a live trade. Check all five entry rules on your chart first."
      : "Your limits allow a live trade, but it's outside your entry hours: 9:45 to 12:00 and 13:30 to 14:45, Monday to Friday.";
  const state = !first ? "ok" : first === "open_trade" ? "open" : "stop";
  return (
    <section className={`verdict ${state}`} aria-live="polite">
      <div>
        <h1>{title}</h1>
        <p>{detail}</p>
        <p className="muted">{dateTime(data.now)} IST</p>
      </div>
      <button type="button" className="primary" onClick={onLog}>
        Log a trade
      </button>
    </section>
  );
}

function Range(props: { title: string; value: number; low: number; high?: number; show: (n: number) => string }) {
  const { title, value, low, high, show } = props;
  const limit = value > 0 && high !== undefined ? high : low;
  const used = Math.min(1, Math.max(0, value / limit));
  return (
    <div className="card">
      <h3>{title}</h3>
      <p className={`figure ${tone(value)}`}>{show(value)}</p>
      <progress max={1} value={used} aria-label={`${title}: share of limit used`} />
      <p className="muted">
        Stops at {show(low)}
        {high !== undefined && ` or ${show(high)}`}
      </p>
    </div>
  );
}

function Stop({ title, stop }: { title: string; stop: StopSize | null }) {
  if (!stop) return null;
  return (
    <div className="card">
      <h3>{title}</h3>
      <p className="figure">{pointsDown(stop.index_stop)} index points</p>
      <p className="muted">
        {stop.capped_by_rule ? "Capped by your index stop rule. " : ""}Premium stop up to {price(stop.premium_stop)} below
        entry, on {stop.quantity} units
      </p>
    </div>
  );
}

function OpenTrade({ trade: t, onOpen }: { trade: Trade; onOpen: () => void }) {
  return (
    <div className="card row">
      <div>
        <h3>
          {t.strike} {t.side} · {t.lots} {t.lots === 1 ? "lot" : "lots"}
          {t.mode === "paper" && <span className="tag">Paper</span>}
        </h3>
        <p>
          Bought at {price(t.entry_premium)}, {dateTime(t.entry_at)}
        </p>
        <p className={t.stop_premium === null ? "bad" : ""}>
          {t.stop_premium === null ? "No stop recorded" : `Premium stop ${price(t.stop_premium)}`}
          {t.index_stop !== null && ` · Index stop ${price(t.index_stop)}`}
          {t.index_target !== null && ` · Index target ${price(t.index_target)}`}
        </p>
      </div>
      <button type="button" onClick={onOpen}>
        Close or edit
      </button>
    </div>
  );
}

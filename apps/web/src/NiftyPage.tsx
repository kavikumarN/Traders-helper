import { useState } from "react";
import { type Answers, type ChartMatch, type MatchImport, type Nifty, market } from "./api";
import { dateTime, price, shares } from "./format";
import { LINES, PriceChart } from "./PriceChart";
import { Problem, messageOf, useLoad } from "./ui";

const yes = (value: boolean) => (value ? "Yes" : "No");

export function NiftyPage() {
  const { data, error, reload } = useLoad(market.nifty, 30_000);
  if (!data) return error ? <Problem>{error}</Problem> : <p className="muted">Loading…</p>;
  const last = data.candles.at(-1);
  return (
    <>
      <h1>Nifty 50 spot, 5 minutes</h1>
      {error && <Problem>{error} The chart below is old.</Problem>}
      {data.source === "sample" ? (
        <p className="notice"><b>Sample prices, not real.</b> Connect Alice Blue in Settings to see Nifty.</p>
      ) : (
        <p className="muted">
          Last closed candle: {last && dateTime(last.time)} IST, {last && price(last.close)}.
          {data.forming && ` Still forming: ${price(data.forming.close)}.`} Volume is the 50 Nifty stocks added up.
        </p>
      )}
      <section className="panel">
        <p className="legend">
          {LINES.map((l) => <span key={l.key}><i style={{ background: l.color }} />{l.label}</span>)}
        </p>
        <PriceChart chart={data} intraday label="Nifty 50 5-minute candles with volume" />
      </section>
      {data.source === "live" && <Match data={data} onChange={() => void reload()} />}
    </>
  );
}

export function matchLine(match: ChartMatch): string {
  if (match.passed) return `Matched: ${match.agreed} of ${match.compared} candles agree.`;
  if (match.compared === 0) return "Not checked yet.";
  return `Not matched yet: ${match.agreed} of ${match.compared} candles agree, over ${match.days} of ${match.needed_days} days.`;
}

function Match({ data, onChange }: { data: Nifty; onChange: () => void }) {
  const [result, setResult] = useState<MatchImport>();
  const [problem, setProblem] = useState<string>();
  const [busy, setBusy] = useState(false);

  async function run(work: () => Promise<unknown>) {
    setProblem(undefined);
    setBusy(true);
    try {
      await work();
      onChange();
    } catch (e) {
      setProblem(messageOf(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section>
      <h2>Does this match your TradingView chart?</h2>
      <p className={data.match.passed ? "good" : "notice"} role="status">
        {matchLine(data.match)}
        {!data.match.passed && " Until it matches, the rule checker always says WAIT."}
      </p>
      <Problem>{problem}</Problem>
      <div className="cards">
        <div className="card">
          <h3>With a file</h3>
          <ol className="steps">
            <li>In TradingView, open Nifty 50 spot at 5 minutes with VWAP and Volume on the chart.</li>
            <li>Scroll left until at least 8 trading days have loaded.</li>
            <li>Open the menu beside the layout name and choose Download chart data. Some TradingView plans may not have it.</li>
          </ol>
          <input
            type="file"
            accept=".csv,text/csv"
            aria-label="TradingView chart file"
            disabled={busy}
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = "";
              if (file) void run(async () => setResult(await market.importChart(file)));
            }}
          />
          {result && <p>Compared {result.compared} candles. {result.agreed} agree.</p>}
        </div>
        <ByEye data={data} busy={busy} onCheck={(time, agrees) => void run(() => market.saveCheck(time, agrees))} />
      </div>
      {result && result.differences.length > 0 && <Differences rows={result.differences} />}
      {data.match.compared > 0 && (
        <p className="actions">
          <button type="button" className="danger" disabled={busy} onClick={() => void run(market.clearChecks)}>
            Clear all comparisons
          </button>
        </p>
      )}
    </section>
  );
}

/** For a trader whose TradingView plan can't download chart data. */
function ByEye(props: { data: Nifty; busy: boolean; onCheck: (time: string, agrees: boolean) => void }) {
  const { data } = props;
  const [time, setTime] = useState<string>();
  const found = data.candles.findIndex((c) => c.time === time);
  const at = found === -1 ? data.candles.length - 1 : found;
  const candle = data.candles[at];
  const answers = data.answers[at];
  if (!candle) return null;
  const show = (value: number | null | undefined) => (value == null ? "—" : price(value));
  const step = (by: number) => setTime(data.candles[Math.min(data.candles.length - 1, Math.max(0, at + by))]?.time);
  const checked = data.checks[candle.time];
  return (
    <div className="card">
      <h3>By eye</h3>
      <p>Compare at least 10 candles on each of {data.match.needed_days} days.</p>
      <div className="actions">
        <button type="button" onClick={() => step(-1)} aria-label="Earlier candle">←</button>
        <b>{dateTime(candle.time)}</b>
        <button type="button" onClick={() => step(1)} aria-label="Later candle">→</button>
        {checked !== undefined && <span className="tag">{checked ? "Agrees" : "Differs"}</span>}
      </div>
      <p>
        Close {price(candle.close)} · EMA 9 {show(data.ema9[at])} · EMA 21 {show(data.ema21[at])} · EMA 50{" "}
        {show(data.ema50[at])} · VWAP {show(data.vwap?.[at])}
      </p>
      <p>Volume {shares(candle.volume)}, 20-bar average {data.average_volume[at] ? shares(data.average_volume[at]) : "—"}</p>
      {answers ? (
        <>
          <p>{words(answers)}</p>
          <div className="actions">
            <button type="button" disabled={props.busy} onClick={() => props.onCheck(candle.time, true)}>My chart agrees</button>
            <button type="button" disabled={props.busy} onClick={() => props.onCheck(candle.time, false)}>It differs</button>
          </div>
        </>
      ) : (
        <p className="muted">Not enough data at this candle. VWAP needs the day's first 4 candles and every stock's volume.</p>
      )}
    </div>
  );
}

const words = (a: Answers) =>
  `CE trend: ${yes(a.ce_trend)}. PE trend: ${yes(a.pe_trend)}. Volume at or above average: ${yes(a.busy)}.`;

function Differences({ rows }: { rows: MatchImport["differences"] }) {
  const show = (value: number | null) => (value === null ? "—" : price(value));
  return (
    <>
      <h3>Candles that differ</h3>
      <div className="scroll">
        <table>
          <thead>
            <tr>
              <th>Candle</th><th>App</th><th>TradingView</th>
              <th className="num">Close</th><th className="num">VWAP</th><th className="num">Volume</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.time}>
                <td>{dateTime(r.time)}</td>
                <td>{words(r.ours)}</td>
                <td>{words(r.theirs)}</td>
                <td className="num">{price(r.our_close)}<small>{price(r.their_close)}</small></td>
                <td className="num">{show(r.our_vwap)}<small>{show(r.their_vwap)}</small></td>
                <td className="num">{shares(r.our_volume)}<small>{shares(r.their_volume)}</small></td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="muted">In each number column, the app's value is on top and TradingView's is below.</p>
    </>
  );
}

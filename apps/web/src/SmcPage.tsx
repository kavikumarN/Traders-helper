import { useCallback, useMemo, useState } from "react";
import { type Smc, type SmcMark, market } from "./api";
import { dateTime, price } from "./format";
import { type Marks, PriceChart } from "./PriceChart";
import { Choice, Problem, useLoad } from "./ui";

const SIZES = { "5": "5 min", "15": "15 min" };
const NAMES: Record<SmcMark["kind"], [up: string, down: string]> = {
  equal_levels: ["Equal highs", "Equal lows"],
  sweep: ["Swept low", "Swept high"],
  break_of_structure: ["Break of structure, up", "Break of structure, down"],
  change_of_character: ["Change of character, up", "Change of character, down"],
  order_block: ["Bullish order block", "Bearish order block"],
  fair_value_gap: ["Bullish fair value gap", "Bearish fair value gap"],
};
const SHORT: Partial<Record<SmcMark["kind"], string>> = { sweep: "Sweep", break_of_structure: "BOS", change_of_character: "CHoCH" };
const LEVELS = { swing: "a swing", equal: "equal", previous_day: "yesterday's" };
/** More zones than this would hide the candles. */
const ZONES = 4;

function name(m: SmcMark): string {
  const [up, down] = NAMES[m.kind];
  if (m.kind !== "sweep" || !m.level) return m.direction === "up" ? up : down;
  const side = m.direction === "up" ? "low" : "high";
  return `Swept ${LEVELS[m.level]} ${m.level === "equal" ? `${side}s` : side}`;
}

const zone = (m: SmcMark) => (m.low === m.high ? price(m.low) : `${price(m.low)} to ${price(m.high)}`);

export function SmcPage() {
  const [size, setSize] = useState<keyof typeof SIZES>("5");
  const load = useCallback(() => market.smc(size), [size]);
  const { data, error } = useLoad(load, 30_000);
  const marks = useMemo(() => data && drawn(data), [data]);
  if (!data) return error ? <Problem>{error}</Problem> : <p className="muted">Loading…</p>;
  return (
    <>
      <div className="heading">
        <div>
          <h1>Smart Money Concepts, Nifty 50 spot</h1>
          <p className="muted">Background only. It never changes your entry rules or the BUY and WAIT decision.</p>
        </div>
        <Choice label="Candles" value={size} options={SIZES} onChange={setSize} />
      </div>
      {error && <Problem>{error} The marks below are old.</Problem>}
      {data.source === "sample" && (
        <p className="notice"><b>Sample prices, not real.</b> Connect Alice Blue in Settings to see Nifty.</p>
      )}
      <Now data={data} />
      <section className="panel">
        <PriceChart chart={data} intraday marks={marks} label={`Nifty 50 ${SIZES[size]} candles with SMC marks`} />
        <p className="muted">Dotted lines are the nearest order blocks and fair value gaps that price hasn't traded through.</p>
      </section>
      <section>
        <h2>Confirmed marks, newest first</h2>
        <div className="scroll">
          <table>
            <thead><tr><th>Confirmed at close of</th><th>Mark</th><th>Price</th><th>Status</th></tr></thead>
            <tbody>
              {data.marks.slice(0, 30).map((m) => (
                <tr key={`${m.kind}${m.direction}${m.from}${m.confirmed}${m.low}`}>
                  <td>{dateTime(m.confirmed)}</td>
                  <td className={m.direction === "up" ? "good" : "bad"}>{name(m)}</td>
                  <td>{zone(m)}</td>
                  <td className="muted">
                    {(m.kind === "order_block" || m.kind === "fair_value_gap") && (m.unused ? "Not traded through" : "Used")}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
      <section>
        <h2>What the marks mean here</h2>
        <ul>
          <li><b>Swing:</b> a high with two lower highs on each side, or a low with two higher lows. It's known two candles later.</li>
          <li><b>Sweep:</b> a candle goes through a level and closes back inside it. The arrow shows where price may turn.</li>
          <li><b>Break of structure (BOS):</b> a close beyond the last swing, with the trend. <b>Change of character (CHoCH)</b> is the same against the trend.</li>
          <li><b>Order block:</b> the last opposite candle before the move that broke structure.</li>
          <li><b>Fair value gap:</b> three candles where the first and third are at least 3 points apart.</li>
          <li><b>Equal highs or lows:</b> two swings within 5 points of each other.</li>
        </ul>
        <p className="muted">Other traders and TradingView scripts use different definitions, so their marks can differ.</p>
      </section>
    </>
  );
}

function Now({ data }: { data: Smc }) {
  const { swing_high: high, swing_low: low, last, trend } = data;
  const place = high !== null && low !== null && last !== null && high > low ? (last - low) / (high - low) : null;
  const where =
    place === null ? "—" : place > 1 ? "Above the range" : place < 0 ? "Below the range" : place > 0.5 ? "Premium half" : "Discount half";
  return (
    <section className="cards">
      <div className="card">
        <h3>Structure</h3>
        <p className={`figure ${trend === "up" ? "good" : trend === "down" ? "bad" : ""}`}>
          {trend === null ? "None yet" : trend === "up" ? "Up" : "Down"}
        </p>
        <p className="muted">Direction of the last break</p>
      </div>
      <div className="card">
        <h3>Place in the last range</h3>
        <p className="figure">{where}</p>
        <p className="muted">
          {low === null || high === null ? "No range yet" : `Last swing low ${price(low)}, last swing high ${price(high)}`}
        </p>
      </div>
      <div className="card">
        <h3>Forming, not confirmed</h3>
        {data.forming.length === 0 ? (
          <p>Nothing on the current candle.</p>
        ) : (
          data.forming.map((m) => <p key={`${m.kind}${m.direction}${m.low}`}>{name(m)}, {zone(m)}</p>)
        )}
        <p className="muted">These can vanish before the candle closes.</p>
      </div>
    </section>
  );
}

function drawn(data: Smc): Marks {
  const near = (m: SmcMark) => Math.abs((m.low + m.high) / 2 - (data.last ?? 0));
  return {
    points: data.marks
      .flatMap((m) => {
        const text = SHORT[m.kind];
        return text ? [{ time: m.confirmed, direction: m.direction, text }] : [];
      })
      .reverse(),
    zones: data.marks.filter((m) => m.unused).sort((a, b) => near(a) - near(b)).slice(0, ZONES),
  };
}

import { useCallback, useState } from "react";
import { type OptionChain, type OptionView, market } from "./api";
import { date, dateTime, percent, price, rupees, shares, signedPrice } from "./format";
import { Choice, Problem, tone, useLoad } from "./ui";
import { BUILDUPS } from "./words";

/** Strikes shown on each side of ATM until the trader asks for all. */
const NEAR = 6;

export function OptionsPage() {
  const [expiry, setExpiry] = useState<string>();
  const load = useCallback(() => market.options(expiry), [expiry]);
  const { data, error } = useLoad(load, 30_000);
  const [all, setAll] = useState(false);
  if (!data) return error ? <Problem>{error}</Problem> : <p className="muted">Loading…</p>;
  const middle = data.strikes.findIndex((s) => s.strike === data.atm);
  const shown = all || middle < 0 ? data.strikes : data.strikes.slice(Math.max(0, middle - NEAR), middle + NEAR + 1);
  return (
    <>
      <h1>Nifty options</h1>
      {error && <Problem>{error} The prices below are old.</Problem>}
      <p className="muted">
        Prices at {dateTime(data.as_of)} IST. Alice Blue doesn't send volatility, delta or decay, so the app estimates them
        from the premiums.
      </p>
      <Choice
        label="Expiry"
        value={data.expiry}
        options={Object.fromEntries(data.expiries.map((e) => [e, date(e)]))}
        onChange={setExpiry}
      />
      {!data.expiry_ok && <p className="notice">Your expiry rule doesn't allow buying this one now.</p>}
      <section>
        <h2>The strikes your rules allow</h2>
        <div className="cards">
          <Pick data={data} side="ce" steps={0} />
          <Pick data={data} side="ce" steps={-1} />
          <Pick data={data} side="pe" steps={0} />
          <Pick data={data} side="pe" steps={1} />
        </div>
      </section>
      <section>
        <h2>Chain</h2>
        <div className="scroll">
          <table className="chain">
            <thead>
              <tr>
                <th>CE activity</th><th>OI</th><th>IV</th><th>Delta</th><th>Chg</th><th>CE</th>
                <th className="strike">Strike</th>
                <th>PE</th><th>Chg</th><th>Delta</th><th>IV</th><th>OI</th><th>PE activity</th>
              </tr>
            </thead>
            <tbody>
              {shown.map((s) => {
                const [ce, pe] = [cells(s.ce), cells(s.pe)];
                return (
                  <tr key={s.strike} className={s.strike === data.atm ? "atm" : ""}>
                    {[...ce].reverse()}
                    <td className="strike">{s.strike}</td>
                    {pe}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
        <p className="actions">
          <button type="button" onClick={() => setAll(!all)}>{all ? "Show strikes near ATM" : `Show all ${data.strikes.length} strikes`}</button>
        </p>
      </section>
      <section>
        <h2>Open interest, as background</h2>
        <p>
          Put/call ratio {data.put_call_ratio?.toFixed(2) ?? "—"} · Max pain {data.max_pain ?? "—"} · Most call OI at{" "}
          {data.most_call_oi ?? "—"} · Most put OI at {data.most_put_oi ?? "—"}
        </p>
        <p className="muted">
          These cover only the {data.strikes.length} strikes Alice Blue sends. "Buildup" compares price and open interest with
          yesterday's close: price and OI both up is a long buildup, price down with OI up is a short buildup. None of this is
          an entry rule.
        </p>
      </section>
    </>
  );
}

const delta = (value: number | null) => value?.toFixed(2) ?? "—";
const volatility = (value: number | null) => (value === null ? "—" : `${(value * 100).toFixed(1)}%`);

function cells(o: OptionView) {
  return [
    <td key="last">{o.last > 0 ? price(o.last) : "—"}</td>,
    <td key="change" className={tone(o.change)}>{o.change === null ? "—" : signedPrice(o.change)}</td>,
    <td key="delta">{delta(o.delta)}</td>,
    <td key="iv">{volatility(o.volatility)}</td>,
    <td key="oi">{shares(o.oi)}</td>,
    <td key="buildup" className="muted">{o.buildup ? BUILDUPS[o.buildup] : "—"}</td>,
  ];
}

function Pick({ data, side, steps }: { data: OptionChain; side: "ce" | "pe"; steps: number }) {
  const at = data.strikes.findIndex((s) => s.strike === data.atm);
  const row = at < 0 ? undefined : data.strikes[at + steps];
  if (!row) return null;
  const o = row[side];
  const assumed = steps === 0 ? data.delta_atm : data.delta_itm1;
  const off = o.delta !== null && Math.abs(Math.abs(o.delta) - assumed) > 0.1;
  return (
    <div className="card">
      <h3>{row.strike} {side.toUpperCase()}, {steps === 0 ? "ATM" : "1 strike ITM"}</h3>
      <p className="figure">
        {price(o.last)}{" "}
        {o.change !== null && o.last > o.change && (
          <small className={tone(o.change)}>{percent((o.change / (o.last - o.change)) * 100)}</small>
        )}
      </p>
      <p>One lot of {data.lot_size} costs {rupees(o.last * data.lot_size)}</p>
      <p>
        Delta {delta(o.delta)} · IV {volatility(o.volatility)}
        {o.daily_decay !== null && <> · Loses about {rupees(o.daily_decay * data.lot_size)} a day per lot to time</>}
      </p>
      {off && <p className="notice">Settings assumes a delta of {assumed}, so the stop sizes are off for this option.</p>}
    </div>
  );
}

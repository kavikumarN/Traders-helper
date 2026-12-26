import { useState } from "react";
import { type Trade, api } from "./api";
import { dateTime, inR, price, signedRupees } from "./format";
import { Choice, Problem, tone, useLoad } from "./ui";
import { BREAKS, EXITS } from "./words";

const FILTERS = { all: "All", live: "Live", paper: "Paper", broken: "Broke a rule" };

export function TradeLog(props: { onLog: () => void; onOpen: (trade: Trade) => void }) {
  const { data: trades, error } = useLoad(api.trades);
  const [filter, setFilter] = useState<keyof typeof FILTERS>("all");
  if (!trades) return error ? <Problem>{error}</Problem> : <p className="muted">Loading…</p>;
  const shown = trades.filter(
    (t) => filter === "all" || (filter === "broken" ? !t.void_reason && t.breaks.length > 0 : t.mode === filter),
  );
  return (
    <>
      <div className="heading">
        <h1>Trade log</h1>
        <button type="button" className="primary" onClick={props.onLog}>Log a trade</button>
      </div>
      <Problem>{error}</Problem>
      {trades.length === 0 ? (
        <p>No trades yet. Start with the ones you've taken since your trial began.</p>
      ) : (
        <>
          <Choice label="Show" value={filter} options={FILTERS} onChange={setFilter} />
          {shown.length === 0 ? (
            <p className="muted">No trades match this filter.</p>
          ) : (
            <div className="scroll">
              <table>
                <thead>
                  <tr>
                    <th>Entry</th><th>Option</th><th className="num">Bought</th><th className="num">Sold</th>
                    <th className="num">Net</th><th className="num">Result</th><th>Exit</th><th>Rules</th><th></th>
                  </tr>
                </thead>
                <tbody>{shown.map((t) => <Row key={t.id} trade={t} onOpen={() => props.onOpen(t)} />)}</tbody>
              </table>
            </div>
          )}
        </>
      )}
    </>
  );
}

function Row({ trade: t, onOpen }: { trade: Trade; onOpen: () => void }) {
  return (
    <tr className={t.void_reason ? "void" : ""}>
      <td>{dateTime(t.entry_at)}</td>
      <td>
        {t.strike} {t.side} × {t.lots}
        {t.mode === "paper" && <span className="tag">Paper</span>}
      </td>
      <td className="num">{price(t.entry_premium)}</td>
      <td className="num">{t.exit_premium === null ? "Open" : price(t.exit_premium)}</td>
      <td className={`num ${tone(t.net)}`}>
        {t.net !== null && signedRupees(t.net)}
        {t.net !== null && t.charges === null && <small>charges estimated</small>}
      </td>
      <td className={`num ${tone(t.result_r)}`}>{t.result_r !== null && inR(t.result_r)}</td>
      <td>{t.exit_reason && EXITS[t.exit_reason]}</td>
      <td>
        {t.void_reason ? (
          `Void: ${t.void_reason}`
        ) : t.breaks.length > 0 ? (
          t.breaks.map((b) => <span key={b} className="tag warn">{BREAKS[b]}</span>)
        ) : (t.rules.includes(null) || t.index_stop === null || t.index_target === null) && t.setup !== "opening_range" ? (
          <span className="muted">Rules or Nifty levels not noted</span>
        ) : (
          <span className="good">All followed</span>
        )}
      </td>
      <td>{!t.void_reason && <button type="button" onClick={onOpen}>Edit</button>}</td>
    </tr>
  );
}

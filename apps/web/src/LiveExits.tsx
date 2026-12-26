import { useState } from "react";
import { type ExitsView, type Switches, api } from "./api";
import { dateTime, price } from "./format";
import { Problem, messageOf, useLoad } from "./ui";

const OFF: Switches = { target: false, trailing: false };

/** The two switches for real orders, what each open trade is doing, and every change made. */
export function LiveExits() {
  const { data, error, reload } = useLoad(api.exits, 5_000);
  const [asked, setAsked] = useState<Switches>();
  const [ready, setReady] = useState(false);
  const [problem, setProblem] = useState<string>();
  if (!data) return error ? <Problem>{error}</Problem> : <p className="muted">Loading…</p>;
  const { switches } = data;
  const on = switches.target || switches.trailing;

  async function save(next: Switches) {
    try {
      await api.saveSwitches(next);
      setAsked(undefined);
      setReady(false);
      setProblem(undefined);
    } catch (e) {
      setProblem(messageOf(e));
    }
    await reload();
  }
  const flip = (name: keyof Switches) => {
    const next = { ...switches, [name]: !switches[name] };
    // Turning something off is always immediate. Turning it on changes real orders, so it asks first.
    if (switches[name]) void save(next);
    else setAsked(next);
  };
  const row = (name: keyof Switches, title: string, detail: string) => (
    <div className="card row">
      <div>
        <h3>{title}</h3>
        <p>{detail}</p>
      </div>
      <button type="button" role="switch" aria-checked={switches[name]} aria-label={title} onClick={() => flip(name)}>
        {switches[name] ? "On" : "Off"}
      </button>
    </div>
  );
  return (
    <section>
      <h2>Your real exit order</h2>
      {error && <Problem>{error} What you see below is old.</Problem>}
      <p className="notice">
        <b>Not proven yet.</b> This has only been tested against a pretend order book. Your written trial rules use a fixed
        stop and target, so turning these on changes the trial. Watch paper trades below first.
      </p>
      {on && !data.connected && <Problem><b>A switch is on, but the app isn't logged in to Alice Blue today.</b> Nothing is running.</Problem>}
      {row("trailing", "Auto trailing stop", "Raises your stop order after a 5-minute candle closes far enough ahead. It never lowers it.")}
      {row("target", "Auto target", switches.trailing
        ? "Sells 4R ahead, because the trailing stop is on too."
        : "Sells at the premium target you logged. With the trailing stop on, it sells 4R ahead instead.")}
      {asked && (
        <div className="problem" role="alertdialog" aria-label="Confirm">
          <p><b>This lets the app change your real stop order at Alice Blue.</b></p>
          <ul>
            <li>You still place every trade, and its SL order, yourself. Then log the trade here with the same quantity.</li>
            <li>It works only while this app is open, logged in and online. If it stops, your last order stays as it is.</li>
            <li>At the target, your stop becomes a sell order. If the price falls back first, the stop is put back within seconds. In between, you have no stop.</li>
            <li>Alice Blue must have the fixed IP address of the computer that runs this app registered, or it will refuse the changes.</li>
            <li>The 5-minute close beyond your Nifty stop, the 4-candle exit and the 15:10 exit are still yours to do.</li>
          </ul>
          <label className="check"><input type="checkbox" checked={ready} onChange={(e) => setReady(e.target.checked)} /> I understand, and I'm watching the first trades myself.</label>
          <div className="actions">
            <button type="button" className="primary" disabled={!ready} onClick={() => void save(asked)}>Turn on</button>
            <button type="button" onClick={() => { setAsked(undefined); setReady(false); }}>Cancel</button>
          </div>
        </div>
      )}
      <Problem>{problem}</Problem>
      {on && <p className="actions"><button type="button" className="danger" onClick={() => void save(OFF)}>Turn both off now</button></p>}
      <h2 className="part">Open trades today</h2>
      {data.trades.length === 0 && <p className="muted">None being followed. Trades appear while the market is open and Alice Blue is connected.</p>}
      {data.trades.map((t) => (
        <p key={t.trade_id} className={t.needs_you ? "problem" : ""}>
          {t.needs_you && <b>Needs you: </b>}{t.message}
          {t.price !== null && <span className="muted"> Premium {price(t.price)} at {dateTime(t.at)}.</span>}
        </p>
      ))}
      {data.log.length > 0 && <Log log={data.log} />}
    </section>
  );
}

function Log({ log }: { log: ExitsView["log"] }) {
  return (
    <>
      <h2 className="part">What it did</h2>
      <div className="scroll">
        <table>
          <thead><tr><th>Time</th><th>Order</th><th>What happened</th></tr></thead>
          <tbody>
            {log.map((l, i) => (
              // Lines have no id, and new ones are only added at the top.
              <tr key={log.length - i}>
                <td>{dateTime(l.at)}</td>
                <td>{l.real ? <span className="tag warn">Real</span> : <span className="tag">Paper</span>}</td>
                <td>{l.message}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}

/** One line on the dashboard, shown only when there's something to know. */
export function ExitsLine() {
  const { data } = useLoad(api.exits, 5_000);
  if (!data) return null;
  const on = data.switches.target || data.switches.trailing;
  const trouble = data.trades.filter((t) => t.needs_you);
  if (on && !data.connected) return <Problem><b>Auto exits aren't running.</b> Log in to Alice Blue in Settings.</Problem>;
  if (on && trouble.length > 0) return <Problem><b>Auto exits need you.</b> {trouble.map((t) => t.message).join(" ")}</Problem>;
  const following = data.trades.map((t) => t.message).join(" ");
  return on ? <p className="notice"><b>Auto exits are on for real orders.</b> {following}</p> : null;
}

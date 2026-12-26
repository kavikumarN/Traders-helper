import { type FormEvent, useState } from "react";
import {
  type Answer, ApiError, type Levels, type MarketEvent, type Replay, type SideCheck, type Signal, type SignalView,
  type Trade, type WaitReason, market,
} from "./api";
import { date, dateTime, fromPaise, istNow, price, toPaise } from "./format";
import { Field, Problem, messageOf, useLoad } from "./ui";
import { BLOCKS, EXITS, RULES } from "./words";

const DECISIONS = { buy_ce: "BUY CE", buy_pe: "BUY PE", wait: "WAIT" };
const time = (text: string) => text.slice(11, 16);

export function RuleChecker({ openTrades }: { openTrades: Trade[] }) {
  const { data, error, reload } = useLoad(market.signal, 5_000);
  if (!data) return error ? <section><h2>Rule checker</h2><Problem>{error}</Problem></section> : null;
  const live = data.decision !== "wait";
  const unverified = data.source === "sample" || !data.match.passed;
  return (
    <section>
      <h2>Rule checker</h2>
      {error && <Problem>{error} The answers below are old.</Problem>}
      <div className={`verdict ${live ? "ok" : "stop"}`} aria-live="polite">
        <div>
          <h1>{DECISIONS[data.decision]}</h1>
          {live && data.signal ? <Plan signal={data.signal} /> : (
            <ul>{data.reasons.map((r) => <li key={JSON.stringify(r)}>{reason(r)}</li>)}</ul>
          )}
          {data.early.length > 0 && (
            <p>
              <b>Early warning, not a signal:</b> the {data.early.join(" and ")} trend and pullback would pass if the current
              candle closed now.
            </p>
          )}
        </div>
      </div>
      {openTrades.map((t) => (
        <DueExits key={t.id} trade={t} due={data.exits[t.id] ?? []} />
      ))}
      <div className="scroll">
        <table>
          <thead>
            <tr>
              <th>
                Rule{data.candle && <>, at the {time(data.candle.time)} candle{unverified && " (unverified)"}</>}
              </th>
              {data.sides.map((s) => <th key={s.side}>{s.side}</th>)}
            </tr>
          </thead>
          <tbody>
            {RULES.map((rule, i) => (
              <tr key={rule}>
                <td>{i + 1}. {rule}</td>
                {data.sides.map((s) => <Result key={s.side} answer={s.rules[i] ?? null} unverified={unverified && (i === 1 || i === 3)} />)}
              </tr>
            ))}
            <tr>
              <td>Index stop, from a break of the candle</td>
              {data.sides.map((s) => <td key={s.side}>{level(s.index_stop, s.stop_points)}</td>)}
            </tr>
            <tr>
              <td>Target, from your levels</td>
              {data.sides.map((s) => <td key={s.side}>{level(s.target, s.target_points)}</td>)}
            </tr>
          </tbody>
        </table>
      </div>
      <div className="cards tools">
        <LevelsForm key={`${data.levels.resistance}/${data.levels.support}`} levels={data.levels} onSaved={() => void reload()} />
        <Events events={data.events} onChange={() => void reload()} />
        <ReplayCard />
      </div>
    </section>
  );
}

const level = (at: number | null, points: number | null) =>
  at === null || points === null ? "—" : `${price(at)} (${price(points)} points)`;

function Result({ answer, unverified }: { answer: Answer; unverified: boolean }) {
  return (
    <td className={answer === null || unverified ? "muted" : answer ? "good" : "bad"}>
      {answer === null ? "Can't tell yet" : answer ? "Yes" : "No"}
      {answer !== null && unverified && ", unverified"}
    </td>
  );
}

function reason(r: WaitReason): string {
  switch (r.why) {
    case "sample": return "These are sample prices. Connect Alice Blue in Settings.";
    case "chart_not_matched": return "The app's chart hasn't been matched to your TradingView chart. Do that on the Nifty screen.";
    case "data_stale": return "The newest closed candle hasn't arrived, so the data is stale.";
    case "market_closed": return "The market is closed.";
    case "blocked": return `${BLOCKS[r.block].title}. ${BLOCKS[r.block].detail}`;
    case "event": return `${r.name} is at ${time(r.at)}. No entries within 30 minutes of it.`;
    case "settings_needed": return "Set your start capital and trial start in Settings.";
    case "lot_size": return `Alice Blue lists ${r.broker} units per lot, but Settings says ${r.settings}. Correct Settings first.`;
    case "no_expiry": return "No listed expiry fits your rules today.";
    case "no_setup": return "No side has passed all five rules in the last two candles.";
  }
}

function Plan({ signal: s }: { signal: Signal }) {
  const over = s.side === "CE" ? "above" : "below";
  return (
    <>
      <p>
        Buy only if Nifty trades {over} <b>{price(s.trigger)}</b> before {time(s.enter_before)}. Set the stop order at once.
      </p>
      <ul>
        <li>Don't chase: skip the trade once Nifty is {over} {price(s.skip_beyond)}.</li>
        {s.strikes.map((k) => (
          <li key={k.strike}>
            {k.strike} {s.side} ({k.moneyness === "atm" ? "ATM" : "1 strike ITM"}), expiry {s.expiry && date(s.expiry)}: premium
            stop about {price(k.premium_stop)} below your entry, from the delta in Settings
          </li>
        ))}
        <li>Nifty stop {price(s.index_stop)}, Nifty target {price(s.target)}</li>
      </ul>
    </>
  );
}

function DueExits({ trade, due }: { trade: Trade; due: SignalView["exits"][string] }) {
  if (due.length === 0) return null;
  return (
    <Problem>
      <b>{trade.strike} {trade.side}: an exit rule has been met.</b> {due.map((d) => EXITS[d]).join(", ")}. This is judged
      on Nifty candles, so check your premium too.
    </Problem>
  );
}

function LevelsForm({ levels, onSaved }: { levels: Levels; onSaved: () => void }) {
  const [form, setForm] = useState({ resistance: fromPaise(levels.resistance), support: fromPaise(levels.support) });
  const [errors, setErrors] = useState<Record<string, string>>({});
  async function save(event: FormEvent) {
    event.preventDefault();
    const values = { resistance: toPaise(form.resistance), support: toPaise(form.support) };
    const bad = Object.entries(values).filter(([, v]) => Number.isNaN(v)).map(([k]) => [k, "Enter a number."]);
    if (bad.length > 0) return setErrors(Object.fromEntries(bad));
    try {
      await market.saveLevels(values);
      setErrors({});
      onSaved();
    } catch (e) {
      setErrors(e instanceof ApiError && Object.keys(e.fields).length > 0 ? e.fields : { support: messageOf(e) });
    }
  }
  const input = (name: "resistance" | "support", label: string) => (
    <Field label={label} error={errors[name]}>
      <input inputMode="decimal" value={form[name]} onChange={(e) => setForm((f) => ({ ...f, [name]: e.target.value }))} />
    </Field>
  );
  return (
    <form className="card" onSubmit={(e) => void save(e)} noValidate>
      <h3>Today's Nifty levels</h3>
      {input("resistance", "Next resistance (CE target)")}
      {input("support", "Next support (PE target)")}
      <button type="submit">Save levels</button>
    </form>
  );
}

function Events({ events, onChange }: { events: MarketEvent[]; onChange: () => void }) {
  const [at, setAt] = useState(() => istNow());
  const [name, setName] = useState("");
  const [problem, setProblem] = useState<string>();
  async function run(work: () => Promise<void>) {
    try {
      await work();
      setProblem(undefined);
      onChange();
    } catch (e) {
      setProblem(e instanceof ApiError && Object.values(e.fields)[0] ? Object.values(e.fields)[0] : messageOf(e));
    }
  }
  return (
    <form
      className="card"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        void run(async () => {
          await market.addEvent({ id: crypto.randomUUID(), at: `${at}:00`, name });
          setName("");
        });
      }}
    >
      <h3>Scheduled events</h3>
      {events.map((e) => (
        <p key={e.id}>
          {dateTime(e.at)}: {e.name}{" "}
          <button type="button" onClick={() => void run(() => market.deleteEvent(e.id))}>Remove</button>
        </p>
      ))}
      <Field label="Time (IST)"><input type="datetime-local" value={at} onChange={(e) => setAt(e.target.value)} /></Field>
      <Field label="Event"><input value={name} placeholder="RBI policy" onChange={(e) => setName(e.target.value)} /></Field>
      <Problem>{problem}</Problem>
      <button type="submit">Add event</button>
    </form>
  );
}

const missed = (s: SideCheck) => RULES.flatMap((_, i) => (s.rules[i] === true ? [] : [i + 1]));

function ReplayCard() {
  const [day, setDay] = useState("");
  const [result, setResult] = useState<Replay>();
  const [problem, setProblem] = useState<string>();
  async function run(event: FormEvent) {
    event.preventDefault();
    if (!day) return setProblem("Pick a day.");
    try {
      setResult(await market.replay(day));
      setProblem(undefined);
    } catch (e) {
      setProblem(messageOf(e));
    }
  }
  return (
    <form className="card" onSubmit={(e) => void run(e)} noValidate>
      <h3>Replay a past day</h3>
      <Field label="Day" hint="Uses the levels you saved that day"><input type="date" value={day} onChange={(e) => setDay(e.target.value)} /></Field>
      <Problem>{problem}</Problem>
      <button type="submit">Replay</button>
      {result && (
        <>
          <p>
            {result.candles === 0
              ? "No candles saved for this day."
              : `${result.rows.length} of ${result.candles} candles passed the trend and pullback rules.`}
            {result.source === "sample" && " These are sample prices."}
          </p>
          <ul>
            {result.rows.map((r) => (
              <li key={r.time + r.side.side}>
                {time(r.time)} {r.side.side} at {price(r.close)}:{" "}
                {missed(r.side).length === 0 ? <b className="good">all five passed</b> : `rule ${missed(r.side).join(", ")} not met`}
              </li>
            ))}
          </ul>
        </>
      )}
    </form>
  );
}

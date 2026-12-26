import { useState } from "react";
import { type GroupName, type Review, type ReviewGroup, type RuleVerdict, market } from "./api";
import { dateTime, inR, rupees, signedRupees } from "./format";
import { Choice, Field, Problem, messageOf, tone, useLoad } from "./ui";
import { BREAKS, RULES } from "./words";

const NAMES: Record<GroupName, string> = {
  all: "All live trades", ce: "CE", pe: "PE", morning: "Morning entries", afternoon: "Afternoon entries",
  followed_rules: "Followed every rule", broke_rule: "Broke a rule", with_sweep: "After a liquidity sweep",
  without_sweep: "No sweep before entry", paper: "Paper trades",
};
const VERDICTS: Record<RuleVerdict, string> = { keep: "Keep", change: "Change", stop: "Stop" };
/** The names the server stores, in the order shown. */
const DECIDE: [string, string][] = [
  ["window", RULES[0]], ["trend", RULES[1]], ["pullback", RULES[2]], ["volume", RULES[3]], ["stop_and_target", RULES[4]],
  ["strike_and_expiry", "ATM or 1 strike ITM, in the expiry week your rules name"],
  ["exits", "Exits: stop, 5-minute close, 4 candles, target, 15:10"],
  ["daily_limits", "Two buys a day, and the daily and weekly limits"],
  ["setup_b", "Setup B, the opening range, on paper only"],
];

/** How far a number of trades can be trusted. */
function trust(trades: number): string {
  if (trades < 20) return `${trades} closed ${trades === 1 ? "trade" : "trades"}. Judge only your discipline until you have 20.`;
  if (trades < 50) return `${trades} closed trades. Patterns can show, but they can still be luck. Wait for 50 to 100.`;
  if (trades < 100) return `${trades} closed trades. Enough to start judging the setup. 100 is better.`;
  return `${trades} closed trades. Enough to judge the setup, though past results don't promise future ones.`;
}

export function ReviewPage() {
  const { data, error, reload } = useLoad(market.review);
  if (!data) return error ? <Problem>{error}</Problem> : <p className="muted">Loading…</p>;
  const all = data.groups.find((g) => g.name === "all");
  if (!all) return null;
  return (
    <>
      <h1>Review since your trial started</h1>
      <Problem>{error}</Problem>
      <p className="notice" role="status">{trust(all.trades)}</p>
      {all.trades > 0 && <Totals data={data} all={all} />}
      <section>
        <h2>Groups</h2>
        <div className="scroll">
          <table>
            <thead>
              <tr>
                <th>Trades</th><th className="num">Closed</th><th className="num">Won</th><th className="num">Average win</th>
                <th className="num">Average loss</th><th className="num">Average R</th><th className="num">Net</th>
              </tr>
            </thead>
            <tbody>{data.groups.map((g) => <Row key={g.name} group={g} />)}</tbody>
          </table>
        </div>
        <p className="muted">
          Results are after charges. The sweep groups cover only trades whose Nifty candles are saved in the app.
          {data.not_noted > 0 && ` ${data.not_noted} trades are in neither rules group, because their rule answers or Nifty levels are missing.`}
        </p>
      </section>
      <section>
        <h2>Broken rules</h2>
        {data.broken.length === 0 ? <p>None recorded.</p> : (
          <div className="scroll">
            <table>
              <thead><tr><th>Rule</th><th className="num">Trades</th><th className="num">Net of those trades</th></tr></thead>
              <tbody>
                {data.broken.map((b) => (
                  <tr key={b.rule}>
                    <td>{BREAKS[b.rule]}</td><td className="num">{b.trades}</td>
                    <td className={`num ${tone(b.net)}`}>{signedRupees(b.net)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>
      <section>
        <h2>Your decision on each rule</h2>
        <p className="muted">This is a record for you. It doesn't change what the app checks.</p>
        <div className="cards">
          {DECIDE.map(([rule, label]) => (
            <Decide key={rule} rule={rule} label={label} saved={data.decisions.find((d) => d.rule === rule)} onSaved={() => void reload()} />
          ))}
        </div>
      </section>
    </>
  );
}

const money = (value: number | null) => (value === null ? "—" : signedRupees(value));

function Row({ group: g }: { group: ReviewGroup }) {
  return (
    <tr>
      <td>{NAMES[g.name]}</td>
      <td className="num">{g.trades}</td>
      <td className="num">{g.trades === 0 ? "—" : `${Math.round((g.wins / g.trades) * 100)}%`}</td>
      <td className="num">{money(g.average_win)}</td>
      <td className="num">{money(g.average_loss)}</td>
      <td className="num">{g.average_r === null ? "—" : inR(g.average_r)}</td>
      <td className={`num ${tone(g.net)}`}>{g.trades === 0 ? "—" : signedRupees(g.net)}</td>
    </tr>
  );
}

function Totals({ data, all }: { data: Review; all: ReviewGroup }) {
  return (
    <section className="cards">
      <div className="card">
        <h3>Net result</h3>
        <p className={`figure ${tone(all.net)}`}>{signedRupees(all.net)}</p>
        <p className="muted">
          After {rupees(data.charges)} in charges{data.charges_estimated > 0 && `, estimated on ${data.charges_estimated} trades`}
        </p>
      </div>
      <div className="card">
        <h3>Average result</h3>
        <p className={`figure ${tone(all.average_r)}`}>{inR(all.average_r ?? 0)}</p>
        <p className="muted">{all.wins} of {all.trades} won</p>
      </div>
      <div className="card">
        <h3>Worst fall from a high point</h3>
        <p className="figure">{rupees(data.worst_fall)}</p>
        <p className="muted">Adding up trades in the order they closed</p>
      </div>
    </section>
  );
}

function Decide(props: { rule: string; label: string; saved?: Review["decisions"][number]; onSaved: () => void }) {
  const { rule, label, saved, onSaved } = props;
  const [choice, setChoice] = useState<RuleVerdict | "">(saved?.decision ?? "");
  const [note, setNote] = useState(saved?.note ?? "");
  const [problem, setProblem] = useState<string>();
  const changed = choice !== (saved?.decision ?? "") || note.trim() !== (saved?.note ?? "");
  async function save() {
    if (!choice) return setProblem("Choose Keep, Change or Stop.");
    try {
      await market.decide(rule, choice, note);
      setProblem(undefined);
      onSaved();
    } catch (e) {
      setProblem(messageOf(e));
    }
  }
  return (
    <div className="card">
      <Choice<RuleVerdict | ""> label={label} value={choice} options={VERDICTS as Record<RuleVerdict | "", string>} onChange={setChoice} />
      <Field label="Why"><input value={note} maxLength={500} onChange={(e) => setNote(e.target.value)} /></Field>
      <Problem>{problem}</Problem>
      {changed ? (
        <button type="button" onClick={() => void save()}>Save</button>
      ) : (
        saved && <p className="muted">Decided {dateTime(saved.at)}</p>
      )}
    </div>
  );
}

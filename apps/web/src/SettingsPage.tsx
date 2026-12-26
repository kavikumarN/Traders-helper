import { type FormEvent, useState } from "react";
import { AliceBluePanel } from "./AliceBluePanel";
import { ApiError, type Settings, type SettingsDoc, api } from "./api";
import { date, fromPaise, istNow, signedRupees, toPaise } from "./format";
import { Field, Problem, messageOf, tone, useLoad } from "./ui";

type Kind = "money" | "number" | "date" | "yes";

const GROUPS: [string, [keyof Settings, string, Kind, string?][]][] = [
  ["Risk per trade", [
    ["max_risk", "Most you can lose on a trade (₹)", "money", "This is 1R"],
    ["risk_includes_charges", "The limit includes charges", "yes"],
    ["charges_allowance", "Estimated charges per trade (₹)", "money", "An estimate. Correct it from a contract note."],
    ["max_lots", "Most lots per trade", "number"],
    ["lot_size", "Nifty lot size", "number", "Check this with Alice Blue"],
  ]],
  ["Day and week", [
    ["max_buys_per_day", "Buys per day", "number"],
    ["day_profit_limit", "Stop after booking (₹)", "money"],
    ["day_loss_limit", "Stop after losing (₹)", "money"],
    ["week_loss_limit_r", "Weekly loss limit (R)", "number"],
  ]],
  ["Drawdown from the account's peak", [
    ["drawdown_reduce_pct", "Reduce risk at (%)", "number"],
    ["reduced_risk_pct", "Reduced risk (% of account)", "number"],
    ["drawdown_paper_pct", "Paper only at (%)", "number"],
  ]],
  ["Entry", [
    ["max_index_stop", "Widest index stop (points)", "money"],
    ["min_reward_ratio", "Target, as a multiple of the stop", "number"],
    ["delta_atm", "Assumed ATM delta", "number"],
    ["delta_itm1", "Assumed delta, 1 strike ITM", "number"],
    ["tuesday_current_week", "Allow current-week buys on Tuesday before 11:00", "yes"],
  ]],
  ["Account and trial", [
    ["start_capital", "Capital when the trial started (₹)", "money"],
    ["trial_start", "Trial start", "date"],
    ["trial_trades", "Trades in the trial", "number"],
  ]],
];

export function SettingsPage() {
  const { data, error } = useLoad(api.settings);
  return (
    <>
      <h1>Settings</h1>
      <AliceBluePanel />
      <h2 className="part">Your trading rules</h2>
      <p className="muted">Keep these fixed during the trial. Changing a limit partway makes the results hard to compare.</p>
      {data ? <Rules doc={data} /> : <Problem>{error}</Problem>}
      <Deposits />
    </>
  );
}

function Rules({ doc }: { doc: SettingsDoc }) {
  const [version, setVersion] = useState(doc.version);
  const [form, setForm] = useState<Record<string, string | boolean>>(() =>
    Object.fromEntries(
      GROUPS.flatMap(([, fields]) =>
        fields.map(([key, , kind]) => {
          const value = doc.values[key];
          return [key, kind === "yes" ? (value as boolean) : kind === "money" ? fromPaise(value as number) : String(value)];
        }),
      ),
    ),
  );
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [status, setStatus] = useState<{ ok: boolean; text: string }>();

  async function save(event: FormEvent) {
    event.preventDefault();
    const bad: Record<string, string> = {};
    const values = Object.fromEntries(
      GROUPS.flatMap(([, fields]) =>
        fields.map(([key, , kind]) => {
          const raw = form[key];
          if (kind === "yes" || kind === "date") return [key, raw];
          const value = kind === "money" ? toPaise(String(raw)) : String(raw).trim() === "" ? null : Number(raw);
          if (value === null || Number.isNaN(value)) bad[key] = "Enter a number.";
          return [key, value];
        }),
      ),
    ) as unknown as Settings;
    setErrors(bad);
    setStatus(undefined);
    if (Object.keys(bad).length > 0) return;
    try {
      setVersion((await api.saveSettings({ version, values })).version);
      setStatus({ ok: true, text: "Saved." });
    } catch (e) {
      if (e instanceof ApiError) setErrors(e.fields);
      setStatus({ ok: false, text: messageOf(e) });
    }
  }

  return (
    <form onSubmit={(e) => void save(e)} noValidate>
      {GROUPS.map(([title, fields]) => (
        <section key={title}>
          <h2>{title}</h2>
          <div className="grid">
            {fields.map(([key, label, kind, hint]) =>
              kind === "yes" ? (
                <label key={key} className="check">
                  <input
                    type="checkbox"
                    checked={form[key] === true}
                    onChange={(e) => setForm((f) => ({ ...f, [key]: e.target.checked }))}
                  />
                  {label}
                </label>
              ) : (
                <Field key={key} label={label} hint={hint} error={errors[key]}>
                  <input
                    type={kind === "date" ? "date" : "text"}
                    inputMode="decimal"
                    value={String(form[key])}
                    aria-invalid={key in errors}
                    onChange={(e) => setForm((f) => ({ ...f, [key]: e.target.value }))}
                  />
                </Field>
              ),
            )}
          </div>
        </section>
      ))}
      {status && (status.ok ? <p role="status" className="good">{status.text}</p> : <Problem>{status.text}</Problem>)}
      <button type="submit" className="primary">Save settings</button>
    </form>
  );
}

function Deposits() {
  const { data: flows, error, reload } = useLoad(api.cashFlows);
  const [day, setDay] = useState(() => istNow().slice(0, 10));
  const [amount, setAmount] = useState("");
  const [note, setNote] = useState("");
  const [id, setId] = useState(() => crypto.randomUUID() as string);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [problem, setProblem] = useState<string>();

  async function add(event: FormEvent) {
    event.preventDefault();
    const paise = toPaise(amount);
    if (paise === null || Number.isNaN(paise)) return setErrors({ amount: "Enter a number." });
    setErrors({});
    setProblem(undefined);
    try {
      await api.addCashFlow({ id, date: day, amount: paise, note: note.trim() });
      setId(crypto.randomUUID());
      setAmount("");
      setNote("");
      await reload();
    } catch (e) {
      if (e instanceof ApiError && Object.keys(e.fields).length > 0) setErrors(e.fields);
      else setProblem(messageOf(e));
    }
  }

  async function remove(flowId: string) {
    try {
      await api.deleteCashFlow(flowId);
      await reload();
    } catch (e) {
      setProblem(messageOf(e));
    }
  }

  return (
    <section>
      <h2>Deposits and withdrawals</h2>
      <form onSubmit={(e) => void add(e)} noValidate>
        <div className="grid">
          <Field label="Date" error={errors.date}>
            <input type="date" value={day} onChange={(e) => setDay(e.target.value)} />
          </Field>
          <Field label="Amount (₹)" hint="Use a minus sign for a withdrawal" error={errors.amount}>
            <input type="text" value={amount} onChange={(e) => setAmount(e.target.value)} />
          </Field>
          <Field label="Note" error={errors.note}>
            <input type="text" value={note} onChange={(e) => setNote(e.target.value)} />
          </Field>
        </div>
        <button type="submit">Add</button>
      </form>
      <Problem>{problem ?? error}</Problem>
      {flows && flows.length > 0 && (
        <table>
          <tbody>
            {flows.map((f) => (
              <tr key={f.id}>
                <td>{date(f.date)}</td>
                <td className={`num ${tone(f.amount)}`}>{signedRupees(f.amount)}</td>
                <td>{f.note}</td>
                <td><button type="button" onClick={() => void remove(f.id)}>Remove</button></td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

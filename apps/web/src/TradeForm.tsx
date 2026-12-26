import { type FormEvent, useState } from "react";
import { type Answer, ApiError, type ExitReason, type Settings, type Trade, type TradeInput, api } from "./api";
import { estimatedCharges, fromPaise, inR, istNow, rupees, signedRupees, suggestedExpiry, toPaise } from "./format";
import { Choice, Field, Problem, messageOf, tone } from "./ui";
import { EXITS, RULES, SETUPS } from "./words";

type Text =
  | "strike" | "lots" | "lot_size" | "entry_at" | "expiry" | "entry_premium" | "stop_premium" | "target_premium"
  | "index_entry" | "index_stop" | "index_target" | "exit_at" | "exit_premium" | "charges" | "reason" | "notes";

type Form = Pick<TradeInput, "mode" | "setup" | "side" | "moneyness" | "rules"> &
  Record<Text, string> & { exit_reason: ExitReason | "" };

function blank(settings: Settings): Form {
  const now = istNow();
  return {
    mode: "live", setup: "pullback", side: "CE", moneyness: "atm", rules: [null, null, null, null, null],
    strike: "", lots: "1", lot_size: String(settings.lot_size), entry_at: now, expiry: suggestedExpiry(now.slice(0, 10)),
    entry_premium: "", stop_premium: "", target_premium: "", index_entry: "", index_stop: "", index_target: "",
    exit_at: "", exit_premium: "", exit_reason: "", charges: "", reason: "", notes: "",
  };
}

function fromTrade(t: Trade): Form {
  return {
    mode: t.mode, setup: t.setup, side: t.side, moneyness: t.moneyness, rules: t.rules,
    strike: String(t.strike), lots: String(t.lots), lot_size: String(t.lot_size),
    entry_at: t.entry_at.slice(0, 16), expiry: t.expiry,
    entry_premium: fromPaise(t.entry_premium), stop_premium: fromPaise(t.stop_premium),
    target_premium: fromPaise(t.target_premium), index_entry: fromPaise(t.index_entry),
    index_stop: fromPaise(t.index_stop), index_target: fromPaise(t.index_target),
    exit_at: t.exit_at?.slice(0, 16) ?? "", exit_premium: fromPaise(t.exit_premium),
    exit_reason: t.exit_reason ?? "", charges: fromPaise(t.charges), reason: t.reason, notes: t.notes,
  };
}

const PRICES = [
  "entry_premium", "stop_premium", "target_premium", "index_entry", "index_stop", "index_target", "exit_premium", "charges",
] as const;

/** Turns the form into a trade, or says which fields can't be read. The server checks the rest. */
function parse(f: Form): { input: TradeInput } | { errors: Record<string, string> } {
  const errors: Record<string, string> = {};
  const prices = {} as Record<(typeof PRICES)[number], number | null>;
  for (const name of PRICES) {
    prices[name] = toPaise(f[name]);
    if (Number.isNaN(prices[name])) errors[name] = "Enter a number.";
  }
  if (prices.entry_premium === null) errors.entry_premium = "Enter the premium you paid.";
  const whole = (name: "strike" | "lots" | "lot_size") => {
    if (!/^\d+$/.test(f[name].trim())) errors[name] = "Enter a whole number.";
    return Number(f[name]);
  };
  const strike = whole("strike");
  const lots = whole("lots");
  const lot_size = whole("lot_size");
  if (!f.entry_at) errors.entry_at = "Enter the entry time.";
  if (!f.expiry) errors.expiry = "Enter the expiry date.";
  if (Object.keys(errors).length > 0) return { errors };
  return {
    input: {
      mode: f.mode, setup: f.setup, side: f.side, moneyness: f.moneyness, rules: f.rules,
      strike, lots, lot_size, expiry: f.expiry, ...prices, entry_premium: prices.entry_premium ?? 0,
      entry_at: `${f.entry_at}:00`, exit_at: f.exit_at ? `${f.exit_at}:00` : null,
      exit_reason: f.exit_reason || null, reason: f.reason.trim(), notes: f.notes.trim(),
    },
  };
}

export function TradeForm(props: { trade?: Trade; settings: Settings; riskLimit: number; onDone: () => void }) {
  const { trade, settings, onDone } = props;
  // A saved trade is judged by the limit that applied when it was entered.
  const riskLimit = trade?.one_r ?? props.riskLimit;
  const [form, setForm] = useState<Form>(() => (trade ? fromTrade(trade) : blank(settings)));
  // One id for the life of the form, so pressing Save twice can't log two trades.
  const [id] = useState(() => trade?.id ?? crypto.randomUUID());
  const [saved, setSaved] = useState(trade);
  const [file, setFile] = useState<File>();
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [problem, setProblem] = useState<string>();
  const [busy, setBusy] = useState(false);

  const set = <K extends keyof Form>(key: K, value: Form[K]) => setForm((f) => ({ ...f, [key]: value }));
  const text = (name: Text, label: string, extra: { type?: string; hint?: string } = {}) => (
    <Field label={label} hint={extra.hint} error={errors[name]}>
      <input
        type={extra.type ?? "text"}
        inputMode={extra.type ? undefined : "decimal"}
        value={form[name]}
        aria-invalid={name in errors}
        onChange={(e) => set(name, e.target.value)}
      />
    </Field>
  );

  async function save(event: FormEvent) {
    event.preventDefault();
    setProblem(undefined);
    const parsed = parse(form);
    if ("errors" in parsed) {
      setErrors(parsed.errors);
      setProblem("Some fields need correcting. They're marked above.");
      return;
    }
    setErrors({});
    setBusy(true);
    try {
      const result = saved
        ? await api.updateTrade(id, saved.version, parsed.input)
        : await api.createTrade(id, parsed.input);
      // Kept, so that a retry after a failed upload updates this trade.
      setSaved(result);
      if (file) await api.saveScreenshot(id, file);
      onDone();
    } catch (e) {
      if (e instanceof ApiError && Object.keys(e.fields).length > 0) {
        setErrors(e.fields);
        setProblem("Some fields need correcting. They're marked above.");
      } else {
        setProblem(messageOf(e));
      }
    } finally {
      setBusy(false);
    }
  }

  async function voidTrade() {
    if (!saved) return;
    const reason = form.notes.trim();
    if (!reason) {
      setErrors({ notes: "Write why this entry is a mistake, then press Void again." });
      return;
    }
    setBusy(true);
    try {
      await api.voidTrade(id, saved.version, reason.slice(0, 500));
      onDone();
    } catch (e) {
      setProblem(messageOf(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form onSubmit={(e) => void save(e)} noValidate>
      <h1>{trade ? "Edit trade" : "Log a trade"}</h1>

      <section>
        <h2>Option</h2>
        <div className="choices">
          <Choice label="Type" value={form.mode} options={{ live: "Live", paper: "Paper" }} onChange={(v) => set("mode", v)} />
          <Choice label="Side" value={form.side} options={{ CE: "CE", PE: "PE" }} onChange={(v) => set("side", v)} />
          <Choice
            label="Strike type"
            value={form.moneyness}
            options={{ atm: "ATM", itm1: "1 strike ITM", other: "Other" }}
            onChange={(v) => set("moneyness", v)}
          />
          <Choice label="Setup" value={form.setup} options={SETUPS} onChange={(v) => set("setup", v)} />
        </div>
        <div className="grid">
          {text("strike", "Strike")}
          <Field label="Entry time (IST)" error={errors.entry_at}>
            <input
              type="datetime-local"
              value={form.entry_at}
              aria-invalid={"entry_at" in errors}
              onChange={(e) => {
                const value = e.target.value;
                setForm((f) => ({
                  ...f,
                  entry_at: value,
                  // Follow the entry date until the trader picks a different expiry.
                  expiry:
                    value && f.entry_at && f.expiry === suggestedExpiry(f.entry_at.slice(0, 10))
                      ? suggestedExpiry(value.slice(0, 10))
                      : f.expiry,
                }));
              }}
            />
          </Field>
          {text("expiry", "Expiry", { type: "date", hint: "Check for a holiday change" })}
          {text("lots", "Lots")}
          {text("lot_size", "Lot size")}
        </div>
      </section>

      <section>
        <h2>Levels</h2>
        <div className="grid">
          {text("entry_premium", "Premium paid")}
          {text("stop_premium", "Premium stop")}
          {text("target_premium", "Premium target")}
          {text("index_entry", "Nifty at entry")}
          {text("index_stop", "Nifty stop")}
          {text("index_target", "Nifty target")}
        </div>
        <Preview form={form} settings={settings} riskLimit={riskLimit} />
      </section>

      <section>
        <h2>Entry rules</h2>
        <ol className="rules">
          {RULES.map((rule, i) => (
            <li key={rule}>
              <Choice
                label={rule}
                value={form.rules[i] === true ? "yes" : form.rules[i] === false ? "no" : "unset"}
                options={{ yes: "Yes", no: "No", unset: "Not noted" }}
                onChange={(v) => {
                  const rules = [...form.rules] as TradeInput["rules"];
                  rules[i] = ({ yes: true, no: false, unset: null } satisfies Record<string, Answer>)[v];
                  set("rules", rules);
                }}
              />
            </li>
          ))}
        </ol>
        <Field label="Why you took it" error={errors.reason}>
          <textarea rows={2} value={form.reason} onChange={(e) => set("reason", e.target.value)} />
        </Field>
      </section>

      <section>
        <h2>Exit</h2>
        <p className="muted">Leave this empty while the trade is open.</p>
        <div className="grid">
          {text("exit_at", "Exit time (IST)", { type: "datetime-local" })}
          {text("exit_premium", "Exit premium")}
          <Field label="Exit reason" error={errors.exit_reason}>
            <select value={form.exit_reason} onChange={(e) => set("exit_reason", e.target.value as ExitReason | "")}>
              <option value="">Not noted</option>
              {Object.entries(EXITS).map(([value, label]) => (
                <option key={value} value={value}>{label}</option>
              ))}
            </select>
          </Field>
          {text("charges", "Total charges (₹)", {
            hint: `From your contract note. The app estimates it until you enter it.`,
          })}
        </div>
      </section>

      <section>
        <h2>Notes and chart</h2>
        <Field label="Notes" error={errors.notes}>
          <textarea rows={3} value={form.notes} onChange={(e) => set("notes", e.target.value)} />
        </Field>
        <Field label="Chart screenshot" hint="PNG, JPEG or WebP, up to 8 MB">
          <input type="file" accept="image/png,image/jpeg,image/webp" onChange={(e) => setFile(e.target.files?.[0])} />
        </Field>
        {trade?.has_screenshot && (
          <a href={`/api/trades/${trade.id}/screenshot`} target="_blank" rel="noreferrer">
            View the saved screenshot
          </a>
        )}
      </section>

      <Problem>{problem}</Problem>
      <div className="actions">
        <button type="submit" className="primary" disabled={busy}>
          {busy ? "Saving…" : "Save trade"}
        </button>
        <button type="button" onClick={onDone}>Cancel</button>
        {trade && (
          <button type="button" className="danger" disabled={busy} onClick={() => void voidTrade()}>
            Void this entry
          </button>
        )}
      </div>
      {trade && (
        <p className="muted">
          Voiding is for typing mistakes only and can't be undone. The entry stays in the log but stops counting.
        </p>
      )}
    </form>
  );
}

/** Live sums while typing. The server's figures are the ones that get stored. */
function Preview({ form, settings, riskLimit }: { form: Form; settings: Settings; riskLimit: number }) {
  const quantity = Number(form.lots) * Number(form.lot_size);
  const entry = toPaise(form.entry_premium);
  const stop = toPaise(form.stop_premium);
  const exit = toPaise(form.exit_premium);
  if (!entry || !quantity) return null;
  const cost = (sell: number) => Math.max(settings.charges_allowance, estimatedCharges(quantity, entry, sell));
  const risk = stop === null || Number.isNaN(stop) ? null : (entry - stop) * quantity + (settings.risk_includes_charges ? cost(stop) : 0);
  const charges = toPaise(form.charges) ?? cost(exit ?? 0);
  const net = exit === null || Number.isNaN(exit) || Number.isNaN(charges) ? null : (exit - entry) * quantity - charges;
  return (
    <p className="preview">
      Cost {rupees(entry * quantity)}
      {risk === null ? (
        <> · <b className="bad">No stop, so the risk is the full cost</b></>
      ) : (
        <> · Risk <b className={risk > riskLimit ? "bad" : ""}>{rupees(risk)}</b> of {rupees(riskLimit)}</>
      )}
      {net !== null && (
        <> · Result <b className={tone(net)}>{signedRupees(net)}</b> ({inR(net / riskLimit)})</>
      )}
    </p>
  );
}

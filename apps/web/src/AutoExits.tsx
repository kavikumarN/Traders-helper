import { type FormEvent, useState } from "react";
import { ApiError, type TrailBar, type TrailPath, type TrailResult, api } from "./api";
import { price, signedRupees, toPaise } from "./format";
import { readBars } from "./candles";
import { Field, Problem, messageOf, tone } from "./ui";

const LEVELS = { entry: "150", stop: "136", target: "178" };
const EXAMPLES = {
  "Runs far": "158 147 156\n167 154 165\n174 160 171\n182 169 180\n193 177 191\n208 188 205\n222 200 218\n219 201 203",
  "Spikes, then fades": "158 147 156\n167 154 165\n182 163 180\n208 178 182\n184 160 163",
  "Turns at the target": "158 147 156\n167 154 165\n179 163 178\n178 160 162",
  "Fails early": "154 146 148\n149 134 137",
};

const ENDINGS: Record<TrailPath["ending"], string> = {
  stop: "First stop hit",
  raised_stop: "Raised stop hit",
  target: "Target hit",
  idle: "4 candles without profit",
  still_open: "Still open at the last candle",
};

export function AutoExits() {
  const [form, setForm] = useState({ ...LEVELS, bars: "" });
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [problem, setProblem] = useState<string>();
  const [example, setExample] = useState<string>();
  const [shown, setShown] = useState<{ bars: TrailBar[]; result: TrailResult; example?: string }>();

  async function compare(values: typeof form, from?: string) {
    setProblem(undefined);
    const wrong: Record<string, string> = {};
    const level = (name: keyof typeof LEVELS) => {
      const value = toPaise(values[name]);
      if (!value) wrong[name] = "Enter a number.";
      return value ?? 0;
    };
    const levels = { entry: level("entry"), stop: level("stop"), target: level("target") };
    const bars = readBars(values.bars);
    if (typeof bars === "string") wrong.bars = bars;
    setErrors(wrong);
    if (typeof bars === "string" || Object.keys(wrong).length > 0) return;
    try {
      setShown({ bars, result: await api.simulateTrail({ ...levels, bars }), example: from });
    } catch (e) {
      if (e instanceof ApiError && Object.keys(e.fields).length > 0) setErrors(e.fields);
      else setProblem(messageOf(e));
    }
  }

  const change = (name: keyof typeof form, value: string) => {
    setForm((f) => ({ ...f, [name]: value }));
    setExample(undefined);
    // The old result no longer belongs to what's typed.
    setShown(undefined);
  };
  const level = (name: keyof typeof LEVELS, label: string) => (
    <Field label={label} error={errors[name]}>
      <input
        inputMode="decimal"
        value={form[name]}
        aria-invalid={name in errors}
        onChange={(e) => change(name, e.target.value)}
      />
    </Field>
  );

  return (
    <>
      <h1>Auto target and trailing stop simulator</h1>
      <p className="notice">
        This only replays candles. It can't place or change an order. Keep your current exit rules for live trades during
        the trial.
      </p>
      <form
        onSubmit={(e: FormEvent) => {
          e.preventDefault();
          void compare(form, example);
        }}
        noValidate
      >
        <section>
          <h2>Option premium</h2>
          <div className="grid">
            {level("entry", "Premium paid")}
            {level("stop", "First stop")}
            {level("target", "Fixed target")}
          </div>
          <Field
            label="5-minute candles after entry"
            hint="Use the option's own chart, not Nifty. One closed candle per line: high low close."
            error={errors.bars}
          >
            <textarea
              rows={6}
              value={form.bars}
              placeholder="High Low Close"
              aria-invalid={"bars" in errors}
              onChange={(e) => change("bars", e.target.value)}
            />
          </Field>
        </section>
        <Problem>{problem}</Problem>
        <div className="actions">
          <button type="submit" className="primary">Compare</button>
          {Object.entries(EXAMPLES).map(([name, bars]) => (
            <button
              key={name}
              type="button"
              onClick={() => {
                const values = { ...LEVELS, bars };
                setForm(values);
                setExample(name);
                void compare(values, name);
              }}
            >
              Example: {name}
            </button>
          ))}
        </div>
      </form>
      {shown && <Result {...shown} />}
      <section>
        <h2>How the stop moves</h2>
        <p>1R is the premium you paid minus your first stop.</p>
        <ul>
          <li>A candle closes 1R ahead: the stop moves to your entry plus charges.</li>
          <li>A candle closes 2R ahead: the stop follows, 1R below the best close.</li>
          <li>The far target, 4R ahead, sells into a spike before it fades. It also ends a longer run early.</li>
          <li>The stop never moves down, and it only moves after a candle has closed.</li>
        </ul>
        <p className="muted">
          A trail gives back up to 1R from the best close, so some trades earn less than a fixed target would. When one
          candle touches both the stop and the target, the stop is assumed to come first. Real fills can be worse. The
          index stop and the 15:10 exit aren't replayed here.
        </p>
      </section>
    </>
  );
}

function Result({ bars, result, example }: { bars: TrailBar[]; result: TrailResult; example?: string }) {
  const { quick, fixed, trailing, both } = result;
  const plans = [
    { name: "Sell at +1% of premium", path: quick, net: result.quick_net },
    { name: "Fixed target", path: fixed, net: result.fixed_net },
    { name: "Trailing stop", path: trailing, net: result.trailing_net },
    { name: "Trailing stop + 4R target", path: both, net: result.both_net },
  ];
  return (
    <section>
      <h2>Result for one lot of {result.quantity}, after charges</h2>
      {example && <p><span className="tag warn">Made-up example</span> {example}</p>}
      <div className="cards">
        {plans.map((plan) => (
          <div className="card" key={plan.name}>
            <h3>{plan.name}</h3>
            <p className={`figure ${tone(plan.net)}`}>{signedRupees(plan.net)}</p>
            <p>{ENDINGS[plan.path.ending]}, {price(plan.path.exit)} at candle {plan.path.stops.length}</p>
          </div>
        ))}
      </div>
      {result.trail_distance < result.average_swing && (
        <p className="notice">
          The trail is tight for this option. It sits {price(result.trail_distance)} below the best close, but one candle
          moves {price(result.average_swing)} on average, so a normal swing can end the trade.
        </p>
      )}
      <div className="scroll">
        <table>
          <thead>
            <tr>
              <th>Candle</th>
              <th className="num">High</th>
              <th className="num">Low</th>
              <th className="num">Close</th>
              <th className="num">Trailing stop</th>
              <th>What happened</th>
            </tr>
          </thead>
          <tbody>
            {bars.map((bar, i) => (
              // Candles have no id of their own and never change order.
              <tr key={i}>
                <td>{i + 1}</td>
                <td className="num">{price(bar.high)}</td>
                <td className="num">{price(bar.low)}</td>
                <td className="num">{price(bar.close)}</td>
                <td className="num">{i < trailing.stops.length ? price(trailing.stops[i] ?? 0) : ""}</td>
                <td>
                  {plans
                    .filter((plan) => plan.path.stops.length === i + 1)
                    .map((plan) => `${plan.name}: ${ENDINGS[plan.path.ending].toLowerCase()}`)
                    .join(". ")}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}

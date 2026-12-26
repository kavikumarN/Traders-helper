import { type FormEvent, useState } from "react";
import { type AliceBlue, ApiError, api } from "./api";
import { dateTime } from "./format";
import { Field, Problem, messageOf, useLoad } from "./ui";

/** Alice Blue needs the exact address, and its login is known to work with 127.0.0.1 but not localhost. */
const RETURN_URL = `${location.origin.replace("//localhost", "//127.0.0.1")}/api/alice-blue/callback`;

export function AliceBluePanel() {
  const { data, error, reload } = useLoad(api.aliceBlue, 5_000);
  const [editing, setEditing] = useState(false);
  const [problem, setProblem] = useState<string>();
  if (!data) return <Problem>{error}</Problem>;

  async function forget() {
    try {
      await api.forgetAliceBlue();
      await reload();
    } catch (e) {
      setProblem(messageOf(e));
    }
  }

  return (
    <section className="panel">
      <h2>Alice Blue</h2>
      <Problem>{problem ?? error ?? data.problem}</Problem>
      {!data.app_code || editing ? (
        <Setup
          onSaved={() => {
            setEditing(false);
            void reload();
          }}
        />
      ) : (
        <>
          {data.client_id ? (
            <>
              <p className="good" role="status">Connected as {data.client_id} for today.</p>
              <Feed feed={data.feed} />
            </>
          ) : (
            <>
              <p>Not logged in today. Alice Blue asks for a fresh login each trading day.</p>
              <p><a className="button" href="/api/alice-blue/login">Log in to Alice Blue</a></p>
              <p className="muted">
                If Alice Blue doesn't bring you back here, check that your app's redirect URL is exactly{" "}
                <code>{RETURN_URL}</code>
              </p>
            </>
          )}
          <div className="actions">
            <button type="button" onClick={() => setEditing(true)}>Change app code or secret</button>
            <button type="button" className="danger" onClick={() => void forget()}>Remove from this app</button>
          </div>
        </>
      )}
    </section>
  );
}

function Feed({ feed }: { feed: AliceBlue["feed"] }) {
  return (
    <>
      {feed.stale && (
        <Problem>
          <b>Data stale.</b> No new Nifty candle for over 4 minutes. If today is a market holiday, ignore this.
        </Problem>
      )}
      {feed.problem && <Problem>Some data didn't load. The app tries again every minute. {feed.problem}</Problem>}
      <ul>
        <li>
          {feed.last_candle
            ? `Last Nifty candle: ${dateTime(feed.last_candle)} IST.`
            : "Downloading about 3 weeks of candles. This takes about a minute."}
        </li>
        {feed.last_candle && (
          <li>
            {feed.behind.length === 0
              ? "All 50 Nifty stocks are up to date."
              : `Waiting for ${feed.behind.length} of 50 Nifty stocks: ${feed.behind.slice(0, 5).join(", ")}${feed.behind.length > 5 ? "…" : "."}`}
          </li>
        )}
        <li>Option chains saved today: {feed.option_minutes_today} minutes. These are saved only while the market is open.</li>
        {feed.lot_size !== null && <li>Nifty lot size in Alice Blue's contract file: {feed.lot_size}.</li>}
      </ul>
    </>
  );
}

function Setup({ onSaved }: { onSaved: () => void }) {
  const [code, setCode] = useState("");
  const [secret, setSecret] = useState("");
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [problem, setProblem] = useState<string>();

  async function save(event: FormEvent) {
    event.preventDefault();
    setErrors({});
    setProblem(undefined);
    try {
      await api.saveAliceBlue(code, secret);
      onSaved();
    } catch (e) {
      if (e instanceof ApiError && Object.keys(e.fields).length > 0) setErrors(e.fields);
      else setProblem(messageOf(e));
    }
  }

  return (
    <form onSubmit={(e) => void save(e)} noValidate autoComplete="off">
      <ol className="steps">
        <li>
          Open <a href="https://a3.aliceblueonline.com/" target="_blank" rel="noopener noreferrer">Alice Blue's developer portal</a>,
          then your app under My Apps.
        </li>
        <li>Set its redirect URL to <code>{RETURN_URL}</code></li>
        <li>Copy its app code and API secret here, then press Save.</li>
        <li>Press Log in to Alice Blue. You type your password only on Alice Blue's page.</li>
      </ol>
      <div className="grid">
        <Field label="App code" error={errors.app_code}>
          <input value={code} spellCheck={false} onChange={(e) => setCode(e.target.value)} />
        </Field>
        <Field label="API secret" error={errors.api_secret} hint="Kept in a file on the computer that runs this app">
          <input type="password" autoComplete="new-password" value={secret} onChange={(e) => setSecret(e.target.value)} />
        </Field>
      </div>
      <Problem>{problem}</Problem>
      <button type="submit" className="primary">Save</button>
    </form>
  );
}

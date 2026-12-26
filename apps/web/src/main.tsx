import { type FormEvent, StrictMode, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { type Quote, type Trade, api, market } from "./api";
import { AutoExits } from "./AutoExits";
import { type Command, TABS, type Tab, readCommand } from "./commands";
import { Dashboard } from "./Dashboard";
import { NiftyPage } from "./NiftyPage";
import { OptionsPage } from "./OptionsPage";
import { ReviewPage } from "./ReviewPage";
import { SettingsPage } from "./SettingsPage";
import { SmcPage } from "./SmcPage";
import { Stocks } from "./Stocks";
import "./styles.css";
import { TradeForm } from "./TradeForm";
import { TradeLog } from "./TradeLog";
import { Problem, isTyping, useLoad } from "./ui";

/** Alice Blue's login comes back to `/?screen=settings`. */
function firstTab(): Tab {
  const asked = new URLSearchParams(location.search).get("screen");
  if (asked) history.replaceState(null, "", "/");
  return TABS.find((t) => t.tab === asked)?.tab ?? "dashboard";
}

function App() {
  const [tab, setTab] = useState<Tab>(firstTab);
  const [symbol, setSymbol] = useState("HDFCBANK");
  // null = a new trade; undefined = the form is closed.
  const [editing, setEditing] = useState<Trade | null>();
  // Otherwise a new screen opens as far down as the last one was scrolled.
  useEffect(() => {
    // In braces because newer browsers return a promise here, which React would take for a cleanup.
    scrollTo(0, 0);
  }, [tab, editing]);
  const { data: quotes, error } = useLoad(market.quotes, 5_000);

  const run = (command: Command) => {
    if ("newTrade" in command) return setEditing(null);
    setEditing(undefined);
    if ("stock" in command) setSymbol(command.stock);
    setTab("stock" in command ? "stocks" : command.tab);
  };

  useEffect(() => {
    const press = (event: KeyboardEvent) => {
      // An open form may hold unsaved work, so shortcuts stay off until it's closed.
      if (isTyping(event) || editing !== undefined) return;
      const target = TABS[Number(event.key) - 1];
      if (target) run({ tab: target.tab });
      else if (event.key.toLowerCase() === "n") {
        event.preventDefault();
        run({ newTrade: true });
      }
    };
    addEventListener("keydown", press);
    return () => removeEventListener("keydown", press);
  });

  const pages = { onLog: () => setEditing(null), onOpen: setEditing };
  return (
    <>
      <header>
        <b>TRADERS HELPER</b>
        <CommandBar stocks={quotes?.quotes ?? []} onRun={run} />
        <nav>
          {TABS.map((t, i) => (
            <button
              key={t.tab}
              type="button"
              aria-current={t.tab === tab ? "page" : undefined}
              onClick={() => run({ tab: t.tab })}
            >
              <kbd>{i + 1}</kbd> {t.label}
            </button>
          ))}
        </nav>
      </header>
      <main>
        {editing !== undefined ? (
          <Editor trade={editing ?? undefined} onDone={() => setEditing(undefined)} />
        ) : tab === "dashboard" ? (
          <Dashboard {...pages} />
        ) : tab === "nifty" ? (
          <NiftyPage />
        ) : tab === "stocks" ? (
          <Stocks quotes={quotes} error={error} symbol={symbol} onSelect={setSymbol} />
        ) : tab === "options" ? (
          <OptionsPage />
        ) : tab === "smc" ? (
          <SmcPage />
        ) : tab === "log" ? (
          <TradeLog {...pages} />
        ) : tab === "exits" ? (
          <AutoExits />
        ) : tab === "review" ? (
          <ReviewPage />
        ) : (
          <SettingsPage />
        )}
      </main>
      <footer>
        <kbd>/</kbd> command <kbd>1</kbd>–<kbd>{TABS.length}</kbd> screens <kbd>N</kbd> new trade <kbd>↑</kbd> <kbd>↓</kbd> change stock
      </footer>
    </>
  );
}

function CommandBar({ stocks, onRun }: { stocks: Quote[]; onRun: (command: Command) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const [text, setText] = useState("");
  const [unknown, setUnknown] = useState(false);

  useEffect(() => {
    const press = (event: KeyboardEvent) => {
      if (event.key !== "/" || isTyping(event)) return;
      event.preventDefault();
      input.current?.focus();
    };
    addEventListener("keydown", press);
    return () => removeEventListener("keydown", press);
  }, []);

  function submit(event: FormEvent) {
    event.preventDefault();
    const command = readCommand(text, stocks);
    setUnknown(!command);
    if (!command) return;
    setText("");
    input.current?.blur();
    onRun(command);
  }

  return (
    <form className="command" onSubmit={submit}>
      <input
        ref={input}
        value={text}
        list="commands"
        placeholder="Stock or screen, then Enter"
        aria-label="Command: type a stock or a screen name"
        aria-invalid={unknown}
        autoComplete="off"
        spellCheck={false}
        onChange={(e) => {
          setText(e.target.value);
          setUnknown(false);
        }}
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          setText("");
          setUnknown(false);
          input.current?.blur();
        }}
      />
      <datalist id="commands">
        {TABS.map((t) => <option key={t.word} value={t.word}>{t.label}</option>)}
        <option value="NEW">Log a trade</option>
        {stocks.map((s) => <option key={s.symbol} value={s.symbol}>{s.name}</option>)}
      </datalist>
      {unknown && <span className="bad" role="alert">Not found</span>}
    </form>
  );
}

const loadLimits = async () => {
  const [settings, dashboard] = await Promise.all([api.settings(), api.dashboard()]);
  return { settings: settings.values, riskLimit: dashboard.account.risk_limit };
};

function Editor({ trade, onDone }: { trade?: Trade; onDone: () => void }) {
  const { data, error } = useLoad(loadLimits);
  if (!data) return <Problem>{error}</Problem>;
  return <TradeForm trade={trade} {...data} onDone={onDone} />;
}

const root = document.getElementById("root");
if (!root) throw new Error("The page has no #root element.");
createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

import { StrictMode, useState } from "react";
import { createRoot } from "react-dom/client";
import { type Trade, api } from "./api";
import { Dashboard } from "./Dashboard";
import { SettingsPage } from "./SettingsPage";
import "./styles.css";
import { TradeForm } from "./TradeForm";
import { TradeLog } from "./TradeLog";
import { Problem, useLoad } from "./ui";

const TABS = { dashboard: "Dashboard", log: "Trade log", settings: "Settings" };
type Tab = keyof typeof TABS;

function App() {
  const [tab, setTab] = useState<Tab>("dashboard");
  // null = a new trade; undefined = the form is closed.
  const [editing, setEditing] = useState<Trade | null>();
  const show = (next: Tab) => {
    setEditing(undefined);
    setTab(next);
  };
  const pages = { onLog: () => setEditing(null), onOpen: setEditing };
  return (
    <>
      <header>
        <b>Traders Helper</b>
        <nav>
          {(Object.entries(TABS) as [Tab, string][]).map(([key, label]) => (
            <button key={key} type="button" aria-current={key === tab ? "page" : undefined} onClick={() => show(key)}>
              {label}
            </button>
          ))}
        </nav>
      </header>
      <main>
        {editing !== undefined ? (
          <Editor trade={editing ?? undefined} onDone={() => setEditing(undefined)} />
        ) : tab === "dashboard" ? (
          <Dashboard {...pages} />
        ) : tab === "log" ? (
          <TradeLog {...pages} />
        ) : (
          <SettingsPage />
        )}
      </main>
    </>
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

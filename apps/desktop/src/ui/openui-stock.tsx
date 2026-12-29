// The prices an OpenUI `StockChart` draws, read from the server.
import { useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ChartView } from "../chat/chart-view.tsx";
import { compareStocks, type Chart } from "../chat/charts.ts";
import { HoldPictures } from "../share/held-picture-view.tsx";
import { pressedInView, settle } from "../share/steady.ts";
import { invoke } from "./tauri.ts";

type StockState = { kind: "loading" } | { kind: "drawn"; chart: Chart } | { kind: "failed" };

/// A ticker as the server takes one, so that no other words of the card get on a button.
const TICKER = /^[A-Z0-9.^=_-]{1,20}$/;

/// The prices of `symbols`. Where another person's text can speak they wait for a press that names
/// each ticker, as the card picked them and Yahoo Finance reads them.
export function StockChartView({ symbols, range }: { symbols: readonly string[]; range: string }) {
  const held = useContext(HoldPictures), wanted = symbols.join(" ");
  const [allowed, setAllowed] = useState<string | null>(null);

  if (!held || allowed === wanted) return <Prices symbols={symbols} range={range} />;
  if (!symbols.every(symbol => TICKER.test(symbol))) return <div className="oui-chart-empty">These prices cannot be read</div>;
  return <div className="oui-chart-empty"><AskForPrices key={wanted} symbols={symbols} load={() => setAllowed(wanted)} /></div>;
}

function AskForPrices({ symbols, load }: { symbols: readonly string[]; load(): void }) {
  const button = useRef<HTMLButtonElement>(null);
  // It can come under the pointer, in the place of one for other tickers.
  useLayoutEffect(() => { if (button.current) settle(button.current); }, []);
  return <button ref={button} type="button" className="dbtn" onClick={pressedInView(load)}>Load prices from Yahoo Finance ({symbols.join(", ")})</button>;
}

/// Prices read when the block is drawn, so an old reply's chart is up to date.
function Prices({ symbols, range }: { symbols: readonly string[]; range: string }) {
  const [state, setState] = useState<StockState>({ kind: "loading" });
  const wanted = symbols.join(" ");

  useEffect(() => {
    let gone = false;
    setState({ kind: "loading" });
    Promise.all(wanted.split(" ").map(symbol => invoke<Chart>("stock_chart", { symbol, range }))).then(
      charts => {
        const chart = compareStocks(charts);
        if (!gone) setState(chart ? { kind: "drawn", chart } : { kind: "failed" });
      },
      (error: unknown) => {
        console.warn("reading stock prices:", error);
        if (!gone) setState({ kind: "failed" });
      },
    );
    return () => { gone = true; };
  }, [wanted, range]);

  switch (state.kind) {
    case "loading": return <div className="oui-chart-empty">Reading prices</div>;
    case "failed": return <div className="oui-chart-empty">No prices for {symbols.join(", ")}</div>;
    case "drawn": return <ChartView initial={state.chart} />;
  }
}

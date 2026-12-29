// The prices an OpenUI `StockChart` draws, read from the server.
import { useEffect, useState } from "react";
import { ChartView } from "../chat/chart-view.tsx";
import { compareStocks, type Chart } from "../chat/charts.ts";
import { invoke } from "./tauri.ts";

type StockState = { kind: "loading" } | { kind: "drawn"; chart: Chart } | { kind: "failed" };

/// Prices read when the block is drawn, so an old reply's chart is up to date.
export function StockChartView({ symbols, range }: { symbols: readonly string[]; range: string }) {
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

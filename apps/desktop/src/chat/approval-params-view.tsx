import { memo, useMemo } from "react";
import { children, countLabel, parseArguments, startsFolded, type Param, type ParamEntry } from "./approval-params-state.ts";

/// An approval card's "All parameters", folded until opened: every argument
/// the call sends, nested values indented under their key, long lists folded
/// and secrets masked by the server. Nothing when the card carries none.
export const AllParameters = memo(function AllParameters({ json }: { json: unknown }) {
  const entries = useMemo(() => parseArguments(json), [json]);
  if (entries === null) return null;

  return <details className="dparams">
    <summary>All parameters</summary>
    <Entries entries={entries} />
  </details>;
});

function Entries({ entries }: { entries: readonly ParamEntry[] }) {
  return <ul>{entries.map((entry, i) => <EntryRow key={`${i}:${entry.key}`} entry={entry} />)}</ul>;
}

function EntryRow({ entry: { key, value } }: { entry: ParamEntry }) {
  if (value.kind === "list" || value.kind === "map") {
    const inner = children(value);
    if (inner.length === 0) return <li><span className="k">{key}:</span> <span className="v lit">{value.kind === "list" ? "[]" : "{}"}</span></li>;
    if (startsFolded(value)) return <li><details><summary><span className="k">{key}:</span> <span className="v n">{countLabel(value)}</span></summary><Entries entries={inner} /></details></li>;
    return <li><span className="k">{key}:</span><Entries entries={inner} /></li>;
  }

  return <li><span className="k">{key}:</span> <Scalar value={value} /></li>;
}

function Scalar({ value }: { value: Exclude<Param, { kind: "list" | "map" }> }) {
  switch (value.kind) {
    case "text": return <span className="v">{value.text}</span>;
    case "literal": return <span className="v lit">{value.text}</span>;
    case "masked": return <span className="v masked" title="Hidden: a secret">hidden</span>;
  }
}

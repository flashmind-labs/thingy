import { useEffect } from "react";
import { useStore } from "zustand";
import { Icon } from "../ui/icons.tsx";
import { MOBILE } from "../ui/platform.ts";
import { useLayer } from "../ui/parts.ts";
import type { ChatBody } from "../ui/turn.ts";
import { focusAsk } from "./chat.ts";
import { closeReadMode, readMode, turnPage, watchPull, type OpenReply, type Pull } from "./read-mode.ts";

const place = ({ page, titles, running }: OpenReply) => `${page + 1} of ${titles.length}${running ? " so far" : ""}`;

const useOpen = (body: ChatBody) => useStore(readMode, ({ open }) => open?.body === body ? open : null);

function leave() {
  closeReadMode();
  focusAsk();
}

/// Above the page: the way out, the prompt it answers, and where in the reply it is.
export function ReadHead({ body }: { body: ChatBody }) {
  const open = useOpen(body), pull = useStore(readMode, state => state.pull);
  const shown = open !== null;
  // Escape on a computer closes what is on top first (bar/keys.ts); a phone's Back asks the layers.
  useLayer(shown && MOBILE, leave);
  useEffect(() => shown ? watchPull(body) : undefined, [body, shown]);
  if (!open) return null;

  return <div className="dread dread-head">
    <button type="button" className="dread-close" aria-label="Leave Read mode" title={MOBILE ? "Leave Read mode" : "Leave Read mode (Esc)"} onClick={leave}><Icon name="cross" /></button>
    <b title={open.prompt}>{open.prompt}</b>
    <span aria-live="polite">{place(open)}</span>
    {pull?.way === -1 && <PullBar pull={pull} />}
  </div>;
}

/// Under the page: the pages before and after it.
export function ReadFoot({ body }: { body: ChatBody }) {
  const open = useOpen(body), pull = useStore(readMode, state => state.pull);
  if (!open) return null;
  const { page, titles, running } = open, last = page === titles.length - 1;

  return <div className="dread dread-foot" role="group" aria-label="Pages of this reply">
    <button type="button" className="prev" disabled={page === 0} aria-label={page ? `Previous: ${titles[page - 1]}` : "Previous"} onClick={() => turnPage(page - 1)}><Icon name="chev" /><span>{titles[page - 1] ?? "Previous"}</span></button>
    <button type="button" className="next" disabled={last} aria-label={last ? "Next" : `Next: ${titles[page + 1]}`} onClick={() => turnPage(page + 1)}><span>{titles[page + 1] ?? (running ? "Writing…" : "End")}</span><Icon name="chev" /></button>
    {pull?.way === 1 && <PullBar pull={pull} />}
  </div>;
}

/// How much further to scroll to get to another prompt.
function PullBar({ pull }: { pull: Pull }) {
  return <div className="dpull" aria-hidden="true"><span>Keep scrolling: {pull.to}</span><i><i style={{ width: `${pull.done * 100}%` }} /></i></div>;
}

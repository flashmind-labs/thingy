import { useState } from "react";
import { ArrowUp, Pencil } from "lucide-react";
import type { Starter } from "../desktop/src/chat/welcome-content.tsx";
import { useHold } from "../desktop/src/ui/hold.ts";
import { Sheet } from "./ui";

/// A suggestion on the start screen: a tap sends its prompt, and a press and
/// hold shows the whole prompt first.
export function StarterButton({
  starter,
  send,
  edit,
}: {
  starter: Starter;
  send: (text: string) => void;
  edit: (text: string) => void;
}) {
  const [shown, show] = useState(false);
  const press = useHold(
    () => send(starter.prompt),
    () => show(true),
  );
  return (
    <>
      <button className="dbtn" aria-haspopup="dialog" {...press}>
        {starter.title}
      </button>
      {shown && (
        <Prompt
          starter={starter}
          send={send}
          edit={edit}
          close={() => show(false)}
        />
      )}
    </>
  );
}

function Prompt({
  starter: { title, prompt },
  send,
  edit,
  close,
}: {
  starter: Starter;
  send: (text: string) => void;
  edit: (text: string) => void;
  close: () => void;
}) {
  function use(action: (text: string) => void) {
    close();
    action(prompt);
  }
  return (
    <Sheet
      label="Suggested prompt"
      title={prompt === title ? "" : title}
      close={close}
    >
      <p className="prompt">{prompt}</p>
      <div className="acts">
        <button className="dbtn" onClick={() => use(edit)}>
          <Pencil size={17} />
          Edit
        </button>
        <button className="dbtn pri" onClick={() => use(send)}>
          <ArrowUp size={18} />
          Send
        </button>
      </div>
    </Sheet>
  );
}

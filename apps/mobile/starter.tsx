import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { ArrowUp, Pencil } from "lucide-react";
import type { Starter } from "../desktop/src/chat/welcome-content.tsx";
import { useHold } from "./hold";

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
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current?.showModal();
    // The sheet takes the focus, so no button looks picked.
    ref.current?.focus();
  }, []);
  function use(action: (text: string) => void) {
    close();
    action(prompt);
  }
  return createPortal(
    <dialog
      className="chat-menu prompt-sheet"
      aria-label="Suggested prompt"
      ref={ref}
      tabIndex={-1}
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget) close();
      }}
    >
      <div>
        {prompt !== title && <h3>{title}</h3>}
        <p>{prompt}</p>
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
      </div>
    </dialog>,
    document.body,
  );
}

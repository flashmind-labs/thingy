import { AvatarFace } from "../ui/avatar.tsx";

/// Things to ask first, for someone who has never used an assistant.
const STARTERS: readonly string[] = [
  "What can you help me with?",
  "What is on my calendar today?",
  "Do I have any important email?",
  "Remind me to call home tomorrow at 10",
];

/// A new chat's greeting: Thingy's face and a few things to ask.
export function Welcome({ send }: { send(text: string): void }) {
  return <div className="dwelcome" id="welcome"><AvatarFace mood="idle" /><h1>Hi, I am Thingy</h1><p>Ask me anything, or pick one of these to start.</p><div className="dstarters">{STARTERS.map(text => <button type="button" className="dbtn" key={text} onClick={() => void send(text)}>{text}</button>)}</div></div>;
}

import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode } from "react";
import { heldPicture, webUrl } from "./held-picture.ts";
import { pressedInView, settle } from "./steady.ts";

/// Whether pictures wait for a press, as in a chat another person shared: the assistant can
/// repeat an address of theirs, or put what it read into one.
export const HoldPictures = createContext(false);

/// Whether a picture of a card loads, waits for a press on its own place, or waits for the card's
/// question about all of them.
export type PictureLeave = "loads" | "own press" | "card's question";
/// How a card outside such a chat treats its pictures.
export interface CardPictures {
  leave(address: string): PictureLeave;
  /// The picture at `address` waits for the card's question, until what this returns is called.
  want(address: string): () => void;
}
/// Null outside a card.
export const CardPicturesContext = createContext<CardPictures | null>(null);

/// Whether a picture may load, and the place that shows until then. `does` says what a press does.
export function useHeldPicture(url: string | null, alt: string, does = "Load picture"): ReactNode | null {
  const always = useContext(HoldPictures), card = useContext(CardPicturesContext);
  const leave = always ? "own press" : url === null || !card ? "loads" : card.leave(url), want = card?.want;
  const [loaded, setLoaded] = useState<string | null>(null), [read, setRead] = useState<string | null>(null);
  useEffect(() => url !== null && leave === "card's question" ? want?.(url) : undefined, [url, leave, want]);
  if (leave === "loads" || url === null) return null;
  if (leave === "card's question") return <span className="oui-waits" title={webUrl(url)?.host}>{alt}</span>;
  if (loaded === url) return null;

  const place = heldPicture(url, alt, does);
  if (!place) return null;
  const all = place.rest === null || read === url;
  const load = (event: MouseEvent<HTMLElement>) => {
    event.stopPropagation();
    const button = event.currentTarget;
    // A long address shows whole first, as its end can hold what the chat read.
    pressedInView(() => { if (all) return setLoaded(url); setRead(url); settle(button); })(event);
  };
  return <button type="button" className="dheldpic" data-does={does} title={does} aria-label={place.label} onClick={load}><b>{all ? place.rest ?? place.address : place.address}</b><small>{place.alt}</small></button>;
}

/// The button that something of a held card waits for, whose `label` names what it reads and from where.
/// Give it a key by what it reads.
export function AskFirst({ label, read }: { label: string; read(): void }) {
  const button = useRef<HTMLButtonElement>(null);
  // It can come under the pointer, in the place of one for something else.
  useLayoutEffect(() => { if (button.current) settle(button.current); }, []);
  return <button ref={button} type="button" className="dbtn" onClick={pressedInView(read)}>{label}</button>;
}

/// Where a link goes, beside its words.
export const Goes = ({ url }: { url: unknown }) => {
  const to = typeof url === "string" ? webUrl(url) : null;
  return to && <small className="oui-goes">{` ${to.host}`}</small>;
};

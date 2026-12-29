import { createContext, useContext, useState, type MouseEvent, type ReactNode } from "react";
import { heldPicture } from "./held-picture.ts";
import { pressedInView, settle } from "./steady.ts";

/// Whether pictures wait for a press, as in a chat another person shared: the assistant can
/// repeat an address of theirs, or put what it read into one.
export const HoldPictures = createContext(false);
/// In a card elsewhere: a picture waits unless its address is fixed in the card's own text. `loads`:
/// the card loads data. Null outside a card.
export const FixedPictures = createContext<{ fixedPicture(address: string): boolean; loads: boolean } | null>(null);

/// Whether a picture may load, and the place that shows until then.
export function useHeldPicture(url: string | null, alt: string): ReactNode | null {
  const always = useContext(HoldPictures), card = useContext(FixedPictures), hold = always || (url !== null && card !== null && !card.fixedPicture(url));
  const [loaded, setLoaded] = useState<string | null>(null), [read, setRead] = useState<string | null>(null);
  if (!hold || url === null || loaded === url) return null;
  const place = heldPicture(url, alt);
  if (!place) return null;
  const all = place.rest === null || read === url;
  const load = (event: MouseEvent<HTMLElement>) => {
    event.stopPropagation();
    const button = event.currentTarget;
    // A long address shows whole first, as its end can hold what the chat read.
    pressedInView(() => { if (all) return setLoaded(url); setRead(url); settle(button); })(event);
  };
  return <button type="button" className="dheldpic" title="Load picture" aria-label={place.label} onClick={load}><b>{all ? place.rest ?? place.address : place.address}</b><small>{place.alt}</small></button>;
}

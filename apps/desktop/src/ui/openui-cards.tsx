// The cards of an OpenUI `Cards`: things to pick from, with their picture.
import { useContext, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { AskFirst, Goes, HoldPictures, useHeldPicture } from "../share/held-picture-view.tsx";
import { settle } from "../share/steady.ts";
import type { Pick } from "./openui-picks.ts";
import { invoke } from "./tauri.ts";

interface Props { pick: Pick; page: string; streaming: boolean; open: (url: string) => void }

export function PickCardView({ pick, page, streaming, open }: Props) {
  const { picture, place } = usePicture(pick.title, page, pick.image, streaming), { away, ask } = useDistance(pick.at, streaming);
  const facts = away === null ? pick.facts : [...pick.facts, away];
  const { status, action } = pick, opens = pick.opens ?? page;
  const day = pick.day && <span className="oui-pick-day"><small>{pick.day.name}</small><b>{pick.day.number}</b></span>;

  return (
    <div className={`oui-pick ${pick.kind}`}>
      {/* The place of a held picture is a button of its own, so it stands over the card's. */}
      {place && <PicturePlace key={place.key}>{place.node}</PicturePlace>}
      <button type="button" className="oui-pick-main" title={opens} onClick={() => open(opens)}>
        {(!place || day) && <span className="oui-pick-img">{picture}{day}</span>}
        <span className="oui-pick-info">
          <span className="oui-pick-title">{pick.title}</span>
          {pick.subtitle && <span className="oui-pick-sub">{pick.subtitle}</span>}
          {facts.length > 0 && <span className="oui-pick-facts">{facts.map((fact, index) => <i key={index}>{fact}</i>)}</span>}
          {status && <span className={`oui-pick-status ${status.tone}`}>{status.text}{status.was && <s>{status.was}</s>}</span>}
          {pick.meta && <span className="oui-pick-sub">{pick.meta}</span>}
          <Goes url={opens} />
        </span>
      </button>
      {ask && <div className="oui-pick-ask">{ask}</div>}
      {action && <button type="button" className="oui-pick-act" title={action.url} onClick={() => open(action.url)}>{action.label}<Goes url={action.url} /></button>}
    </div>
  );
}

function PicturePlace({ children }: { children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  // The place of a picture that was found comes under the pointer that had it looked for.
  useLayoutEffect(() => { if (box.current) settle(box.current); }, []);
  return <div className="oui-pick-ask" ref={box}>{children}</div>;
}

/// The picture the assistant gave; when there is none or it does not load, one the server finds. Until
/// it may load, or the server may look for it, `place` stands for it.
function usePicture(title: string, page: string, given: string | null, streaming: boolean): { picture: ReactNode; place: { key: string; node: ReactNode } | null } {
  const held = useContext(HoldPictures);
  const [broken, setBroken] = useState<readonly string[]>([]);
  const [looked, setLooked] = useState<{ page: string; found: string | null } | null>(null);
  const [shown, setShown] = useState(false);
  const missing = given === null || broken.includes(given), found = looked?.page === page ? looked.found : null;
  // A card still being written may yet get its picture.
  const looks = missing && !streaming && looked?.page !== page;

  const givenPlace = useHeldPicture(missing ? null : given, title);
  const lookPlace = useHeldPicture(looks ? page : null, "By your server: on this page, then by a web search for the title", "Look for a picture");
  // The page chose what was found, so in a held card that waits as well.
  const foundPlace = useHeldPicture(held && missing && found !== null && !broken.includes(found) ? found : null, title);
  const node = givenPlace ?? lookPlace ?? foundPlace, mayLook = looks && lookPlace === null;
  const place = node === null ? null : { key: givenPlace ? "given" : lookPlace ? "look" : "found", node };

  useEffect(() => {
    if (!mayLook) return;
    let gone = false;
    invoke<string | null>("find_picture", { title, url: page }).then(
      found => { if (!gone) setLooked({ page, found }); },
      (error: unknown) => console.warn("finding a card's picture:", error),
    );
    return () => { gone = true; };
  }, [mayLook, title, page]);

  const url = missing ? found : given;
  if (place !== null || url === null || broken.includes(url)) return { picture: null, place };
  return { picture: <img key={url} src={url} alt="" loading="lazy" className={shown ? "on" : undefined} referrerPolicy={held ? "no-referrer" : undefined} onLoad={() => setShown(true)} onError={() => setBroken(was => [...was, url])} />, place: null };
}

/// How far `at` is from the user, such as `650 m`; null until known. In a held card it waits for `ask`.
function useDistance(at: Pick["at"], streaming: boolean): { away: string | null; ask: ReactNode } {
  const held = useContext(HoldPictures);
  const [metres, setMetres] = useState<number | null>(null), [allowed, setAllowed] = useState<string | null>(null);
  const lat = at?.lat ?? null, lng = at?.lng ?? null, place = `${lat},${lng}`, waits = held && allowed !== place;

  useEffect(() => {
    if (lat === null || lng === null || streaming || waits) return;
    let gone = false;
    invoke<number | null>("distance_to", { latitude: lat, longitude: lng }).then(
      away => { if (!gone) setMetres(away); },
      (error: unknown) => console.warn("reading how far a place is:", error),
    );
    return () => { gone = true; };
  }, [lat, lng, streaming, waits]);

  if (at !== null && !streaming && waits) return { away: null, ask: <AskFirst key={place} label="Read from your server how far it is" read={() => setAllowed(place)} /> };
  if (metres === null) return { away: null, ask: null };
  if (metres < 1000) return { away: `${metres} m`, ask: null };
  return { away: metres < 10_000 ? `${(metres / 1000).toFixed(1)} km` : `${Math.round(metres / 1000)} km`, ask: null };
}

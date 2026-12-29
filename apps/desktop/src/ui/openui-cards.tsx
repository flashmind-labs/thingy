// The cards of an OpenUI `Cards`: things to pick from, with their picture.
import { useEffect, useState } from "react";
import type { Pick } from "./openui-picks.ts";
import { invoke } from "./tauri.ts";

interface Props { pick: Pick; page: string; streaming: boolean; open: (url: string) => void }

export function PickCardView({ pick, page, streaming, open }: Props) {
  const away = useDistance(pick.at, streaming);
  const facts = away === null ? pick.facts : [...pick.facts, away];
  const { status, action } = pick;

  return (
    <div className={`oui-pick ${pick.kind}`}>
      <button type="button" className="oui-pick-main" title={pick.opens ?? page} onClick={() => open(pick.opens ?? page)}>
        <span className="oui-pick-img">
          <PickPicture title={pick.title} page={page} given={pick.image} streaming={streaming} />
          {pick.day && <span className="oui-pick-day"><small>{pick.day.name}</small><b>{pick.day.number}</b></span>}
        </span>
        <span className="oui-pick-info">
          <span className="oui-pick-title">{pick.title}</span>
          {pick.subtitle && <span className="oui-pick-sub">{pick.subtitle}</span>}
          {facts.length > 0 && <span className="oui-pick-facts">{facts.map((fact, index) => <i key={index}>{fact}</i>)}</span>}
          {status && <span className={`oui-pick-status ${status.tone}`}>{status.text}{status.was && <s>{status.was}</s>}</span>}
          {pick.meta && <span className="oui-pick-sub">{pick.meta}</span>}
        </span>
      </button>
      {action && <button type="button" className="oui-pick-act" title={action.url} onClick={() => open(action.url)}>{action.label}</button>}
    </div>
  );
}

/// The picture the assistant gave; when there is none or it does not load, one the server finds.
function PickPicture({ title, page, given, streaming }: { title: string; page: string; given: string | null; streaming: boolean }) {
  const [broken, setBroken] = useState<readonly string[]>([]);
  const [found, setFound] = useState<string | null>(null);
  const [shown, setShown] = useState(false);
  const missing = given === null || broken.includes(given);

  useEffect(() => {
    // A card still being written may yet get its picture.
    if (!missing || streaming) return;
    let gone = false;
    invoke<string | null>("find_picture", { title, url: page }).then(
      url => { if (!gone) setFound(url); },
      (error: unknown) => console.warn("finding a card's picture:", error),
    );
    return () => { gone = true; };
  }, [missing, streaming, title, page]);

  const url = missing ? found : given;
  if (url === null || broken.includes(url)) return null;
  return <img key={url} src={url} alt="" loading="lazy" className={shown ? "on" : undefined} onLoad={() => setShown(true)} onError={() => setBroken(was => [...was, url])} />;
}

/// How far `at` is from the user, such as `650 m`; null until known.
function useDistance(at: Pick["at"], streaming: boolean): string | null {
  const [metres, setMetres] = useState<number | null>(null);
  const lat = at?.lat ?? null, lng = at?.lng ?? null;

  useEffect(() => {
    if (lat === null || lng === null || streaming) return;
    let gone = false;
    invoke<number | null>("distance_to", { latitude: lat, longitude: lng }).then(
      away => { if (!gone) setMetres(away); },
      (error: unknown) => console.warn("reading how far a place is:", error),
    );
    return () => { gone = true; };
  }, [lat, lng, streaming]);

  if (metres === null) return null;
  if (metres < 1000) return `${metres} m`;
  return metres < 10_000 ? `${(metres / 1000).toFixed(1)} km` : `${Math.round(metres / 1000)} km`;
}

import { useEffect, useState } from "react";
import { SKINS, detailed, setDetailed, setSkin, skinId } from "../ui/skin.ts";

export function AppearanceView() {
  const [selected, setSelected] = useState(skinId);
  useEffect(() => { const changed = (event: StorageEvent) => { if (event.key === "thingy.skin") setSelected(skinId()); }; window.addEventListener("storage", changed); return () => window.removeEventListener("storage", changed); }, []);
  const [full, setFull] = useState(detailed);

  return <><div className="dskins"><small>How much to show</small><div>{[false, true].map(on => <button className="dskin" key={String(on)} data-detail-pick={on ? "full" : "simple"} aria-pressed={on === full} onClick={() => { setDetailed(on); setFull(on); }}>{on ? "Everything" : "Simple"}</button>)}</div></div>{[false, true].map(light => <div className="dskins" key={String(light)}><small>{light ? "Light" : "Dark"}</small><div>{SKINS.filter(skin => !!skin.light === light).map(skin => <button className="dskin" key={skin.id} data-skin-pick={skin.id} aria-pressed={skin.id === selected} onClick={() => { setSkin(skin.id); setSelected(skin.id); }}><i style={{ background: skin.swatch }} />{skin.name}</button>)}</div></div>)}</>;
}

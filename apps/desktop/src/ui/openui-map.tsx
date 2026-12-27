// Interactive vector map component for OpenUI `Map(...)` blocks.
// Uses OpenFreeMap keyless vector styles (`fiord` and `positron`) via MapLibre GL,
// matching Thingy's active skin and syncing clicked pins with OpenUI `$state`.
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Map as MlMap, Marker as MlMarker } from "maplibre-gl";

export type MapTone = "ok" | "warn" | "err" | "accent" | "muted";

export interface MapPin {
  id: string;
  label: string;
  lat: number;
  lng: number;
  detail: string | null;
  tone: MapTone | null;
}

export interface OpenUiMapProps {
  pins: readonly MapPin[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  onOpenUrl: (url: string, label: string) => void;
  title: string | null;
  height: number;
}

const STYLE_DARK = "https://tiles.openfreemap.org/styles/fiord";
const STYLE_LIGHT = "https://tiles.openfreemap.org/styles/positron";

type MapLibreModule = typeof import("maplibre-gl");
type MapLibreImport = MapLibreModule & { default?: MapLibreModule };
let maplibrePromise: Promise<MapLibreModule> | null = null;
function loadMapLibre(): Promise<MapLibreModule> {
  maplibrePromise ??= import("maplibre-gl").then(raw => {
    const mod: MapLibreImport = raw;
    const ml = typeof mod.Map === "function" ? mod : (mod.default ?? mod);
    if (typeof window !== "undefined") {
      ml.setWorkerUrl(new URL("./maplibre-gl-csp-worker.js", window.location.href).href);
    }
    return ml;
  });
  return maplibrePromise;
}

function pinToneClass(tone: string | null): string {
  switch (tone) {
    case "ok":
    case "warn":
    case "err":
    case "accent":
    case "muted":
      return ` tone-${tone}`;
    default:
      return "";
  }
}

function isLightSkin(): boolean {
  if (typeof document === "undefined") return false;
  const skin = document.documentElement.getAttribute("data-skin") ?? "";
  if (skin.includes("light")) return true;
  if (typeof getComputedStyle === "function") {
    return getComputedStyle(document.documentElement).colorScheme === "light";
  }
  return false;
}

function styleForSkin(): string {
  return isLightSkin() ? STYLE_LIGHT : STYLE_DARK;
}

function pinKey(pins: readonly MapPin[]): string {
  return pins.map(p => `${p.id}:${p.lat.toFixed(5)},${p.lng.toFixed(5)}`).join("|");
}

function mapsUrl(pin: MapPin): string {
  const ll = `${pin.lat.toFixed(6)},${pin.lng.toFixed(6)}`;
  // On Android this opens the Maps app; Apple's address does not.
  if (/Android/i.test(navigator.userAgent)) return `https://www.google.com/maps/search/?api=1&query=${ll}`;
  return `https://maps.apple.com/?ll=${ll}&q=${encodeURIComponent(pin.label)}`;
}

export function OpenUiMap({ pins, selectedId, onSelect, onOpenUrl, title, height }: OpenUiMapProps) {
  const stageRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<MlMap | null>(null);
  const markersRef = useRef<Map<string, { marker: MlMarker; button: HTMLButtonElement }>>(new Map());
  const styleRef = useRef<string>(styleForSkin());
  const onSelectRef = useRef(onSelect);
  onSelectRef.current = onSelect;
  const [ready, setReady] = useState(false);
  const [fallback, setFallback] = useState(false);

  const selected = useMemo(
    () => (selectedId ? pins.find(p => p.id === selectedId) ?? null : null),
    [pins, selectedId],
  );
  const coordsKey = useMemo(() => pinKey(pins), [pins]);

  const fitAll = useCallback(() => {
    const map = mapRef.current;
    if (!map || !pins.length) return;
    if (pins.length === 1) {
      map.easeTo({ center: [pins[0].lng, pins[0].lat], zoom: 13, duration: 250 });
      return;
    }
    let minLng = Infinity, maxLng = -Infinity, minLat = Infinity, maxLat = -Infinity;
    for (const p of pins) {
      if (p.lng < minLng) minLng = p.lng;
      if (p.lng > maxLng) maxLng = p.lng;
      if (p.lat < minLat) minLat = p.lat;
      if (p.lat > maxLat) maxLat = p.lat;
    }
    map.fitBounds(
      [[minLng, minLat], [maxLng, maxLat]],
      { padding: 48, maxZoom: 15, duration: 250 },
    );
  }, [pins]);

  // Mount MapLibre GL lazily inside the stage div and keep its basemap in sync with the skin.
  useEffect(() => {
    const host = stageRef.current;
    if (!host) return;
    let disposed = false;
    let observer: MutationObserver | null = null;
    let resizeObserver: ResizeObserver | null = null;

    void loadMapLibre()
      .then(ml => {
        if (disposed || !stageRef.current) return;
        const initialStyle = styleForSkin();
        styleRef.current = initialStyle;
        const initialCenter: [number, number] = pins.length
          ? [pins[0].lng, pins[0].lat]
          : [-0.48, 38.35];

        let map: MlMap;
        try {
          map = new ml.Map({
            container: host,
            style: initialStyle,
            center: initialCenter,
            zoom: pins.length === 1 ? 13 : 11,
            attributionControl: false,
            dragRotate: false,
            pitchWithRotate: false,
          });
        } catch {
          setFallback(true);
          return;
        }
        mapRef.current = map;
        map.on("error", event => {
          const message = event?.error instanceof Error ? event.error.message : String(event?.error ?? "unknown map error");
          console.warn(`openui-map: ${message}`);
        });
        setReady(true);

        observer = new MutationObserver(() => {
          const next = styleForSkin();
          if (next === styleRef.current || !mapRef.current) return;
          styleRef.current = next;
          mapRef.current.setStyle(next);
        });
        observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-skin"] });

        resizeObserver = new ResizeObserver(() => {
          mapRef.current?.resize();
        });
        resizeObserver.observe(host);
      })
      .catch(() => {
        if (!disposed) setFallback(true);
      });

    return () => {
      disposed = true;
      observer?.disconnect();
      resizeObserver?.disconnect();
      for (const { marker } of markersRef.current.values()) marker.remove();
      markersRef.current.clear();
      mapRef.current?.remove();
      mapRef.current = null;
      setReady(false);
    };
  }, []);

  // Reconcile pin markers whenever pins change or the map finishes mounting.
  useEffect(() => {
    const map = mapRef.current;
    if (!ready || !map) return;
    let cancelled = false;

    void loadMapLibre().then(ml => {
      if (cancelled || mapRef.current !== map) return;
      for (const { marker } of markersRef.current.values()) marker.remove();
      markersRef.current.clear();

      for (const pin of pins) {
        const button = document.createElement("button");
        button.type = "button";
        button.className = `oui-map-pin${pinToneClass(pin.tone)}${pin.id === selectedId ? " selected" : ""}`;
        button.dataset.pinId = pin.id;
        button.setAttribute("aria-pressed", pin.id === selectedId ? "true" : "false");
        button.setAttribute("aria-label", pin.detail ? `${pin.label} (${pin.detail})` : pin.label);

        const dot = document.createElement("span");
        dot.className = "oui-map-pin-dot";
        dot.setAttribute("aria-hidden", "true");
        const text = document.createElement("span");
        text.className = "oui-map-pin-label";
        text.textContent = pin.label;
        button.append(dot, text);

        button.addEventListener("click", event => {
          event.stopPropagation();
          onSelectRef.current(pin.id);
        });

        const marker = new ml.Marker({ element: button, anchor: "bottom" })
          .setLngLat([pin.lng, pin.lat])
          .addTo(map);
        markersRef.current.set(pin.id, { marker, button });
      }

      fitAll();
    });

    return () => { cancelled = true; };
  }, [ready, coordsKey]);

  // Update active pin highlight and pan gently when `$selected` changes.
  useLayoutEffect(() => {
    const map = mapRef.current;
    for (const [id, { marker, button }] of markersRef.current.entries()) {
      const isSelected = id === selectedId;
      button.classList.toggle("selected", isSelected);
      button.setAttribute("aria-pressed", isSelected ? "true" : "false");
      marker.getElement().style.zIndex = isSelected ? "10" : "1";
    }
    if (map && selected) {
      map.easeTo({ center: [selected.lng, selected.lat], zoom: Math.max(map.getZoom(), 13), duration: 250 });
    }
  }, [selectedId, selected]);

  const zoom = (delta: number) => {
    const map = mapRef.current;
    if (!map) return;
    map.easeTo({ zoom: map.getZoom() + delta, duration: 200 });
  };

  return (
    <div className="oui-map" data-selected={selectedId ?? ""}>
      {(title || pins.length > 0) && (
        <div className="oui-map-head">
          {title ? <span className="oui-map-title">{title}</span> : <span />}
          <span className="oui-map-count">{pins.length} {pins.length === 1 ? "pin" : "pins"}</span>
        </div>
      )}

      <div className="oui-map-stage" style={{ height: `${height}px` }}>
        <div ref={stageRef} className="oui-map-canvas" role="region" aria-label={title ?? "Map"} />

        {fallback && pins.length > 0 && (
          <div className="oui-map-fallback">
            {pins.map(pin => (
              <button
                key={pin.id}
                type="button"
                className={`oui-map-pin static${pinToneClass(pin.tone)}${pin.id === selectedId ? " selected" : ""}`}
                data-pin-id={pin.id}
                aria-pressed={pin.id === selectedId}
                onClick={() => onSelect(pin.id)}
              >
                <span className="oui-map-pin-dot" aria-hidden="true" />
                <span className="oui-map-pin-label">{pin.label}</span>
              </button>
            ))}
          </div>
        )}

        {pins.length === 0 && (
          <div className="oui-map-empty">No locations to map</div>
        )}

        {!fallback && (
          <div className="oui-map-controls" role="group" aria-label="Map controls">
            <button type="button" className="oui-map-ctrl" aria-label="Zoom in" title="Zoom in" onClick={() => zoom(1)}>+</button>
            <button type="button" className="oui-map-ctrl" aria-label="Zoom out" title="Zoom out" onClick={() => zoom(-1)}>−</button>
            {pins.length > 0 && (
              <button type="button" className="oui-map-ctrl" aria-label="Fit all pins" title="Fit all pins" onClick={fitAll}>⌖</button>
            )}
          </div>
        )}

        <button
          type="button"
          className="oui-map-attrib"
          title="OpenStreetMap & OpenFreeMap"
          onClick={() => onOpenUrl("https://openfreemap.org/", "OpenFreeMap")}
        >
          © OpenStreetMap · OpenFreeMap
        </button>
      </div>

      {selected && (
        <div className="oui-map-foot">
          <div className="oui-map-picked">
            <b className="oui-map-picked-title">{selected.label}</b>
            {selected.detail && <span className="oui-map-picked-detail">{selected.detail}</span>}
          </div>
          <button
            type="button"
            className="dbtn quiet oui-map-open"
            onClick={() => onOpenUrl(mapsUrl(selected), `Open ${selected.label} in Maps`)}
          >
            Open in Maps
          </button>
        </div>
      )}
    </div>
  );
}

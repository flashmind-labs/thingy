// Interactive vector map component for OpenUI `Map(...)` blocks.
// Uses OpenFreeMap keyless vector styles (`fiord` and `positron`) via MapLibre GL,
// matching Thingy's active skin and syncing clicked pins with OpenUI `$state`.
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { GeoJSONSource, Map as MlMap, Marker as MlMarker } from "maplibre-gl";

export type MapTone = "ok" | "warn" | "err" | "accent" | "muted";

export interface MapPin {
  id: string;
  label: string;
  lat: number;
  lng: number;
  detail: string | null;
  tone: MapTone | null;
}

type LngLat = [lng: number, lat: number];

/// A line between two places. Longitudes may pass 180 to stay beside the last.
export interface MapLine {
  from: LngLat;
  to: LngLat;
  shape: "straight" | "curve" | "dots";
}

export interface OpenUiMapProps {
  pins: readonly MapPin[];
  lines?: readonly MapLine[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  onOpenUrl: (url: string, label: string) => void;
  title: string | null;
  height: number;
}

const STYLE_DARK = "https://tiles.openfreemap.org/styles/fiord";
const STYLE_LIGHT = "https://tiles.openfreemap.org/styles/positron";

const LINES = "thingy-lines";
const NO_LINES: readonly MapLine[] = [];
/// How far a curve rises off the straight line, as a share of its length.
const BEND = 0.18;
const CURVE_STEPS = 48;
/// A trip ends at its edges, so their labels need room, clear of the zoom buttons.
const LINE_PADDING = { top: 52, bottom: 36, left: 72, right: 104 };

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

/// The page of the map's makers.
export const MAP_CREDIT = "https://openfreemap.org/";

/// Where "Open in Maps" goes for `pin`.
export function mapsUrl(pin: Pick<MapPin, "label" | "lat" | "lng">): string {
  const lng = pin.lng - 360 * Math.round(pin.lng / 360);
  const ll = `${pin.lat.toFixed(6)},${lng.toFixed(6)}`;
  // On Android this opens the Maps app; Apple's address does not.
  if (/Android/i.test(navigator.userAgent)) return `https://www.google.com/maps/search/?api=1&query=${ll}`;
  return `https://maps.apple.com/?ll=${ll}&q=${encodeURIComponent(pin.label)}`;
}

/// The points a line goes through. A curve bends to the left of its way, so
/// there and back are two lines.
function linePoints({ from, to, shape }: MapLine): LngLat[] {
  if (shape !== "curve") return [from, to];
  const [x0, y0] = [from[0], mercator(from[1])], [x1, y1] = [to[0], mercator(to[1])];
  const x = (x0 + x1) / 2 - (y1 - y0) * BEND * 2, y = (y0 + y1) / 2 + (x1 - x0) * BEND * 2;

  return Array.from({ length: CURVE_STEPS + 1 }, (_, step): LngLat => {
    const t = step / CURVE_STEPS, a = (1 - t) ** 2, b = 2 * t * (1 - t), c = t ** 2;
    return [a * x0 + b * x + c * x1, latitudeAt(a * y0 + b * y + c * y1)];
  });
}

/// A latitude as the map's height, in the same degrees as a longitude.
function mercator(lat: number): number {
  const most = Math.min(Math.max(lat, -85), 85);
  return Math.log(Math.tan(Math.PI / 4 + most * Math.PI / 360)) * 180 / Math.PI;
}

function latitudeAt(height: number): number {
  return Math.atan(Math.sinh(height * Math.PI / 180)) * 180 / Math.PI;
}

/// Draws `lines` under the pins, in the skin's accent. The style must be loaded.
function drawLines(map: MlMap, lines: readonly MapLine[]) {
  const data = {
    type: "FeatureCollection" as const,
    features: lines.map(line => ({
      type: "Feature" as const,
      properties: { dots: line.shape === "dots" },
      geometry: { type: "LineString" as const, coordinates: linePoints(line) },
    })),
  };
  const source = map.getSource<GeoJSONSource>(LINES);

  if (source) {
    source.setData(data);
    return;
  }

  if (!lines.length) return;
  const color = skinColor(map.getContainer(), "--accent");
  const layout = { "line-cap": "round", "line-join": "round" } as const;
  map.addSource(LINES, { type: "geojson", data });
  map.addLayer({ id: LINES, type: "line", source: LINES, filter: ["!", ["get", "dots"]], layout, paint: { "line-color": color, "line-width": 2.5 } });
  map.addLayer({ id: `${LINES}-dots`, type: "line", source: LINES, filter: ["get", "dots"], layout, paint: { "line-color": color, "line-width": 3, "line-dasharray": [0, 2] } });
}

/// A color variable as a plain color, which is all the map can read.
function skinColor(host: HTMLElement, name: string): string {
  const pen = document.createElement("canvas").getContext("2d");
  const probe = document.createElement("span");
  probe.style.color = `var(${name})`;
  host.append(probe);
  const color = getComputedStyle(probe).color;
  probe.remove();
  if (!pen) return "#888";
  pen.fillStyle = color;
  pen.fillRect(0, 0, 1, 1);
  const [red, green, blue] = pen.getImageData(0, 0, 1, 1).data;
  return `rgb(${red}, ${green}, ${blue})`;
}

export function OpenUiMap({ pins, lines = NO_LINES, selectedId, onSelect, onOpenUrl, title, height }: OpenUiMapProps) {
  const stageRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<MlMap | null>(null);
  const markersRef = useRef<Map<string, { marker: MlMarker; button: HTMLButtonElement }>>(new Map());
  const styleRef = useRef<string>(styleForSkin());
  const styleLoadedRef = useRef(false);
  const linesRef = useRef(lines);
  linesRef.current = lines;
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
    for (const [lng, lat] of [...pins.map((p): LngLat => [p.lng, p.lat]), ...lines.flatMap(linePoints)]) {
      if (lng < minLng) minLng = lng;
      if (lng > maxLng) maxLng = lng;
      if (lat < minLat) minLat = lat;
      if (lat > maxLat) maxLat = lat;
    }
    map.fitBounds(
      [[minLng, minLat], [maxLng, maxLat]],
      { padding: lines.length ? LINE_PADDING : 48, maxZoom: 15, duration: 250 },
    );
  }, [pins, lines]);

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
        // A new skin's style starts without the lines.
        map.on("style.load", () => {
          styleLoadedRef.current = true;
          drawLines(map, linesRef.current);
        });
        map.on("error", event => {
          const message = event?.error instanceof Error ? event.error.message : String(event?.error ?? "unknown map error");
          console.warn(`openui-map: ${message}`);
        });
        setReady(true);

        observer = new MutationObserver(() => {
          const next = styleForSkin();
          if (next === styleRef.current || !mapRef.current) return;
          styleRef.current = next;
          styleLoadedRef.current = false;
          mapRef.current.setStyle(next, { diff: false });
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
      styleLoadedRef.current = false;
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

  useEffect(() => {
    if (ready && mapRef.current && styleLoadedRef.current) drawLines(mapRef.current, lines);
  }, [ready, lines]);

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
          <span className="oui-map-count">{pins.length} {lines.length ? "stop" : "pin"}{pins.length === 1 ? "" : "s"}</span>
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
          onClick={() => onOpenUrl(MAP_CREDIT, "OpenFreeMap")}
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

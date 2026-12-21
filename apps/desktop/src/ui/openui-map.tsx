// Interactive slippy-tile map for OpenUI's `Map` component.
// Loads Leaflet dynamically on first mount so chats without maps never fetch it,
// swaps dark/light CARTO tiles with Thingy's skin, and syncs pin clicks with
// OpenUI `$state` via `onSelect`.
import { useEffect, useRef, useState } from "react";
import type * as Leaflet from "leaflet";

export type MapTone = "ok" | "warn" | "err" | "accent" | "muted";

export interface MapPin {
  id: string;
  label: string;
  lat: number;
  lng: number;
  detail: string | null;
  tone: MapTone | null;
}

interface OpenUiMapProps {
  pins: readonly MapPin[];
  selectedId: string | null;
  title: string | null;
  height: number;
  onSelect: (id: string) => void;
  onOpenUrl: (url: string, label: string) => void;
}

const DARK_TILES = "https://{s}.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}{r}.png";
const LIGHT_TILES = "https://{s}.basemaps.cartocdn.com/rastertiles/voyager/{z}/{x}/{y}{r}.png";
const TILE_SUBDOMAINS = "abcd";
const DEFAULT_CENTER: [number, number] = [20, 0];
const DEFAULT_ZOOM = 2;
const SINGLE_PIN_ZOOM = 14;
const MAX_FIT_ZOOM = 15;
const ATTRIBUTION_URL = "https://www.openstreetmap.org/copyright";

type LeafletModule = typeof import("leaflet");
let leafletPromise: Promise<LeafletModule> | null = null;

function loadLeaflet(): Promise<LeafletModule> {
  leafletPromise ??= import("leaflet").then(mod => {
    const candidate = "default" in mod ? (mod as { default?: unknown }).default : null;
    if (candidate && typeof candidate === "object" && "map" in candidate) {
      return candidate as LeafletModule;
    }
    return mod;
  });
  return leafletPromise;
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

function tileUrlForSkin(): string {
  return isLightSkin() ? LIGHT_TILES : DARK_TILES;
}

function mapsUrl(pin: MapPin): string {
  const ll = `${pin.lat.toFixed(6)},${pin.lng.toFixed(6)}`;
  return `https://maps.apple.com/?ll=${ll}&q=${encodeURIComponent(pin.label)}`;
}

/// Builds a pin button element using textContent (no raw HTML interpolation).
function buildPinElement(pin: MapPin, selected: boolean): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  const toneClass = pin.tone ? ` tone-${pin.tone}` : "";
  button.className = `oui-map-pin${toneClass}${selected ? " selected" : ""}`;
  button.setAttribute("aria-pressed", selected ? "true" : "false");
  button.dataset.pinId = pin.id;

  const dot = document.createElement("span");
  dot.className = "oui-map-pin-dot";
  dot.setAttribute("aria-hidden", "true");

  const text = document.createElement("span");
  text.className = "oui-map-pin-label";
  text.textContent = pin.label;

  button.append(dot, text);
  return button;
}

function fitPins(L: LeafletModule, map: Leaflet.Map, pins: readonly MapPin[]) {
  if (pins.length === 0) {
    map.setView(DEFAULT_CENTER, DEFAULT_ZOOM, { animate: false });
    return;
  }

  if (pins.length === 1) {
    const [only] = pins;
    if (only) map.setView([only.lat, only.lng], SINGLE_PIN_ZOOM, { animate: false });
    return;
  }

  const bounds = L.latLngBounds(pins.map(pin => [pin.lat, pin.lng] as [number, number]));
  map.fitBounds(bounds, { padding: [36, 36], maxZoom: MAX_FIT_ZOOM, animate: false });
}

export function OpenUiMap({ pins, selectedId, title, height, onSelect, onOpenUrl }: OpenUiMapProps) {
  const canvasRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<Leaflet.Map | null>(null);
  const leafletRef = useRef<LeafletModule | null>(null);
  const tilesRef = useRef<Leaflet.TileLayer | null>(null);
  const markersRef = useRef<Map<string, Leaflet.Marker>>(new Map());
  const onSelectRef = useRef(onSelect);
  onSelectRef.current = onSelect;

  const [ready, setReady] = useState(false);
  const [failed, setFailed] = useState(false);
  const boundsKeyRef = useRef<string>("");

  const selectedPin = selectedId === null ? null : (pins.find(pin => pin.id === selectedId) ?? null);
  const coordsKey = pins.map(pin => `${pin.id}:${pin.lat.toFixed(5)},${pin.lng.toFixed(5)}`).join("|");

  // Mount Leaflet once per Map block.
  useEffect(() => {
    const host = canvasRef.current;
    if (!host) return;
    let active = true;
    let map: Leaflet.Map | null = null;
    let resizeObserver: ResizeObserver | null = null;
    let skinObserver: MutationObserver | null = null;

    void loadLeaflet().then(L => {
      if (!active || !canvasRef.current) return;
      leafletRef.current = L;
      map = L.map(canvasRef.current, {
        attributionControl: false,
        zoomControl: false,
        scrollWheelZoom: true,
        worldCopyJump: true,
      });
      mapRef.current = map;

      const tiles = L.tileLayer(tileUrlForSkin(), {
        subdomains: TILE_SUBDOMAINS,
        maxZoom: 19,
      }).addTo(map);
      tilesRef.current = tiles;

      if (typeof ResizeObserver !== "undefined") {
        resizeObserver = new ResizeObserver(() => {
          map?.invalidateSize({ animate: false });
        });
        resizeObserver.observe(canvasRef.current);
      }

      if (typeof MutationObserver !== "undefined") {
        skinObserver = new MutationObserver(() => {
          tilesRef.current?.setUrl(tileUrlForSkin());
        });
        skinObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-skin"] });
      }

      setReady(true);
    }, error => {
      console.warn("loading OpenUI map:", error);
      if (active) setFailed(true);
    });

    return () => {
      active = false;
      resizeObserver?.disconnect();
      skinObserver?.disconnect();
      markersRef.current.clear();
      tilesRef.current = null;
      mapRef.current = null;
      boundsKeyRef.current = "";
      map?.remove();
    };
  }, []);

  // Sync markers and fit bounds when the pin set changes.
  useEffect(() => {
    const L = leafletRef.current;
    const map = mapRef.current;
    if (!ready || !L || !map) return;

    for (const marker of markersRef.current.values()) marker.remove();
    markersRef.current.clear();

    for (const pin of pins) {
      const selected = pin.id === selectedId;
      const icon = L.divIcon({
        html: buildPinElement(pin, selected),
        className: "oui-map-pin-wrap",
        iconSize: [0, 0],
        iconAnchor: [0, 0],
      });
      const marker = L.marker([pin.lat, pin.lng], {
        icon,
        zIndexOffset: selected ? 1000 : 0,
        keyboard: false,
      }).addTo(map);
      marker.on("click", () => onSelectRef.current(pin.id));
      markersRef.current.set(pin.id, marker);
    }

    if (boundsKeyRef.current !== coordsKey) {
      boundsKeyRef.current = coordsKey;
      fitPins(L, map, pins);
    }
  }, [ready, pins, selectedId, coordsKey]);

  // Pan smoothly when the selected pin changes and lies outside the current view.
  useEffect(() => {
    const map = mapRef.current;
    if (!ready || !map || !selectedPin) return;
    const point: [number, number] = [selectedPin.lat, selectedPin.lng];
    if (!map.getBounds().pad(-0.1).contains(point)) {
      map.panTo(point, { animate: true });
    }
  }, [ready, selectedPin]);

  const zoomIn = () => mapRef.current?.zoomIn();
  const zoomOut = () => mapRef.current?.zoomOut();
  const refit = () => {
    if (leafletRef.current && mapRef.current) fitPins(leafletRef.current, mapRef.current, pins);
  };

  return (
    <div className="oui-map" data-selected={selectedPin?.id ?? undefined}>
      {(title || pins.length > 0) && (
        <div className="oui-map-head">
          <span className="oui-map-title">{title ?? "Map"}</span>
          <span className="oui-map-count">
            {pins.length === 1 ? "1 pin" : `${pins.length} pins`}
          </span>
        </div>
      )}

      <div className="oui-map-stage" style={{ height }}>
        <div className="oui-map-canvas" ref={canvasRef} role="region" aria-label={title ?? "Map"} />
        {failed && <div className="oui-map-empty">Map could not load</div>}
        {!failed && pins.length === 0 && <div className="oui-map-empty">No pins to display</div>}

        <div className="oui-map-controls" aria-label="Map controls">
          <button type="button" className="oui-map-ctrl" aria-label="Zoom in" onClick={zoomIn}>+</button>
          <button type="button" className="oui-map-ctrl" aria-label="Zoom out" onClick={zoomOut}>-</button>
          <button type="button" className="oui-map-ctrl" aria-label="Fit all pins" onClick={refit}>
            <svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
              <circle cx="8" cy="8" r="3" />
              <path d="M8 1.5v2.5M8 12v2.5M1.5 8H4M12 8h2.5" strokeLinecap="round" />
            </svg>
          </button>
        </div>

        <button
          type="button"
          className="oui-map-attrib"
          onClick={() => onOpenUrl(ATTRIBUTION_URL, "OpenStreetMap copyright")}
        >
          © OpenStreetMap · © CARTO
        </button>
      </div>

      {selectedPin && (
        <div className="oui-map-foot">
          <div className="oui-map-picked">
            <span className="oui-map-picked-title">{selectedPin.label}</span>
            {selectedPin.detail && <span className="oui-map-picked-detail">{selectedPin.detail}</span>}
          </div>
          <button
            type="button"
            className="dbtn quiet oui-map-open"
            onClick={() => onOpenUrl(mapsUrl(selectedPin), selectedPin.label)}
          >
            Open in Maps
          </button>
        </div>
      )}
    </div>
  );
}

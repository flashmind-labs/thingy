import { useState } from "react";
import {
  siDiscord,
  siGmail,
  siGooglecalendar,
  siLinear,
  siNotion,
  siStripe,
  siTelegram,
  siUmbrel,
  type SimpleIcon,
} from "simple-icons";
import fastmail from "./fastmail.svg";
import github from "../desktop/dist/github.svg";

/// An app the server can connect.
export type App = {
  kind: [0 | 1 | 2];
  configured: boolean;
  logo_url: string | null;
  name: string;
  slug: string;
  connected: boolean;
};
export type Server = {
  icon_url: string | null;
  transport: { kind: string; proxy: unknown } | null;
  name: string;
  id: string;
  connected: boolean;
};
const brands = new Map<string, SimpleIcon>(
  [
    siDiscord,
    siGmail,
    siGooglecalendar,
    siLinear,
    siNotion,
    siStripe,
    siTelegram,
    siUmbrel,
  ].map((icon) => [icon.slug, icon]),
);
const logos = new Map([
  ["fastmail", fastmail],
  ["github", github],
]);
const swatches = [
  "#5747a4",
  "#027965",
  "#2464a7",
  "#aa405e",
  "#a75512",
  "#634e90",
];
/// The logo of an app or server, or its initials.
export function ServiceIcon({ item }: { item: App | Server }) {
  const [failed, setFailed] = useState<string | null>(null);
  const slug = ("slug" in item ? item.slug : item.name)
    .toLowerCase()
    .replace(/[ _-]/g, "");
  const brand = brands.get(slug);
  const supplied =
    "slug" in item
      ? item.logo_url
      : item.transport?.proxy
        ? null
        : item.icon_url;
  const url =
    logos.get(slug) ?? (supplied?.startsWith("https://") ? supplied : null);
  if (brand)
    return (
      <span
        className="service-icon brand"
        data-service={slug}
        aria-hidden="true"
      >
        <svg viewBox="0 0 24 24" fill={"#" + brand.hex}>
          <path d={brand.path} />
        </svg>
      </span>
    );
  if (url && failed !== url)
    return (
      <span className="service-icon" data-service={slug} aria-hidden="true">
        <img
          src={url}
          alt=""
          referrerPolicy="no-referrer"
          onError={() => setFailed(url)}
        />
      </span>
    );
  const words = item.name.trim().split(/[ _-]+/u);
  const initials = words
    .slice(0, 2)
    .map((word) => Array.from(word)[0])
    .join("")
    .toUpperCase();
  const color = Array.from(slug).reduce(
    (n, c) => (n * 31 + c.charCodeAt(0)) % swatches.length,
    0,
  );
  return (
    <span
      aria-hidden="true"
      className="service-icon"
      style={{ backgroundColor: swatches[color] }}
    >
      {initials || "?"}
    </span>
  );
}

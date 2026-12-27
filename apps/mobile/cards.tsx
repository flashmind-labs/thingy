import { isValidElement, useEffect, useRef, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { loadSceneFiles } from "../desktop/src/chat/scene-files.ts";
import { OpenUiBlock } from "../desktop/src/ui/openui.tsx";
import { z } from "zod";
import { openUrl } from "@tauri-apps/plugin-opener";

const amount = z.union([z.number(), z.string()]).nullish();
const product = z.object({
  title: z.string().trim().min(1),
  url: z.url({ protocol: /^https?$/ }),
  store: z.string().nullish(),
  note: z.string().nullish(),
  image: z
    .url({ protocol: /^https$/ })
    .nullish()
    .catch(null),
  price: amount,
  was: amount,
  currency: z.string().nullish(),
  rating: amount,
  reviews: amount,
});
function products(source: string, group: boolean) {
  try {
    const data: unknown = JSON.parse(source);
    const items = group
      ? z.object({ products: z.array(z.unknown()) }).parse(data).products
      : [data];
    return items.slice(0, 6).flatMap((item) => {
      const result = product.safeParse(item);
      return result.success ? [result.data] : [];
    });
  } catch {
    return [];
  }
}
export function Products({
  source,
  group,
}: {
  source: string;
  group: boolean;
}) {
  const items = products(source, group);
  if (!items.length) return null;
  return (
    <div className="product-list">
      {items.map((item, i) => (
        <a
          key={i}
          href={item.url}
          onClick={(e) => {
            e.preventDefault();
            void openUrl(item.url);
          }}
        >
          {item.image && (
            <img
              loading="lazy"
              alt=""
              referrerPolicy="no-referrer"
              src={item.image}
            />
          )}
          <small>{item.store || new URL(item.url).hostname}</small>
          <strong>{item.title}</strong>
          {item.price != null && (
            <span>
              {item.was != null && <del>{item.was} </del>} {item.price}{" "}
              {item.currency}
            </span>
          )}
          {item.rating != null && (
            <small>
              Rating {item.rating}{" "}
              {item.reviews != null && "(" + item.reviews + ")"}
            </small>
          )}
          {item.note && <small>{item.note}</small>}
        </a>
      ))}
    </div>
  );
}

export function Block({
  children,
  action,
  streaming,
}: {
  children: ReactNode;
  action: (text: string) => void;
  streaming: boolean;
}) {
  if (
    !isValidElement<{ className?: string; children: ReactNode }>(children) ||
    typeof children.props.children !== "string"
  )
    return null;
  const source = children.props.children;
  const format = children.props.className?.replace(/^language-/, "");
  if (!streaming && format === "product")
    return <Products source={source} group={false} />;
  if (format === "openui")
    return (
      <OpenUiBlock source={source} streaming={streaming} onAction={action} />
    );
  if (
    !streaming &&
    (format === "mermaid" || format === "svg" || format === "3d")
  ) {
    return <Visual key={source} format={format} source={source} />;
  }
  return null;
}

function Visual({
  format,
  source,
}: {
  format: "mermaid" | "svg" | "3d";
  source: string;
}) {
  const release = useRef(() => {});
  useEffect(() => () => release.current(), []);

  function load(frame: HTMLIFrameElement) {
    const post = (message: object) =>
      frame.contentWindow?.postMessage(
        { kind: "thingy-diagram", ...message },
        "*",
      );
    post({
      action: "render",
      format,
      source,
      expanded: false,
      inset: 0,
      desktop: true,
      dark: getComputedStyle(document.documentElement).colorScheme === "dark",
    });
    if (format !== "3d") return;

    const before = release.current;
    release.current = loadSceneFiles(
      source,
      (id) => invoke<string>("file_data", { id }),
      (file) => post({ action: "file", ...file }),
    );
    before();
  }

  return (
    <iframe
      className="diagram"
      title={format}
      sandbox="allow-scripts"
      referrerPolicy="no-referrer"
      src={format === "3d" ? "diagrams/scene3d.html" : "diagrams/index.html"}
      onLoad={(event) => load(event.currentTarget)}
    />
  );
}

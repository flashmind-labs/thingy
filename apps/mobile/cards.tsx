import { isValidElement, type ReactNode } from "react";
import { OpenUiBlock } from "../desktop/src/ui/openui.tsx";
import { z } from "zod";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { Step } from "./threads";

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
function Products({ source, group }: { source: string; group: boolean }) {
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

export function Steps({ steps }: { steps: Step[] }) {
  return steps.length ? (
    <>
      {" "}
      {steps
        .filter((s) => s.success && s.name === "show_products")
        .map((s) => (
          <Products group key={s.call_id} source={s.output} />
        ))}
      <details
        className="steps"
        open={localStorage.getItem("details") === "full"}
      >
        <summary>
          {steps.length} {steps.length === 1 ? "step" : "steps"}
        </summary>
        {steps.map((step) => (
          <details key={step.call_id}>
            <summary>
              {step.name} · {step.success ? "Done" : "Failed"}
            </summary>
            <pre>{step.output}</pre>
          </details>
        ))}
      </details>
    </>
  ) : null;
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
    return (
      <iframe
        key={source}
        className="diagram"
        title={format}
        sandbox="allow-scripts"
        referrerPolicy="no-referrer"
        src={format === "3d" ? "diagrams/scene3d.html" : "diagrams/index.html"}
        onLoad={(e) =>
          e.currentTarget.contentWindow?.postMessage(
            {
              kind: "thingy-diagram",
              action: "render",
              format,
              source,
              expanded: false,
              inset: 0,
              desktop: true,
              dark:
                getComputedStyle(document.documentElement).colorScheme ===
                "dark",
            },
            "*",
          )
        }
      />
    );
  }
  return null;
}

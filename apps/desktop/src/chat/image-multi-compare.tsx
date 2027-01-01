// Multi-model 2-up and 3-up stage comparison grid for Image Studio.
import { useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { Badge } from "../settings/model-badge.tsx";
import { Icon } from "../ui/icons.tsx";
import {
  formatImageUsage,
  shortModelLabel,
  siblingIterationsFor,
  type ImageEditModelOption,
  type ImageIteration,
  type IterationGroup,
} from "./image-edits-state.ts";
import type { PicFile, ViewerPic } from "./media.ts";
import { ViewerImage } from "./viewer-view.tsx";

export interface MultiBatchEntry {
  readonly file: PicFile;
  readonly modelId: string | null;
}

export interface MultiCompareItem {
  readonly key: string;
  readonly fileId: string | null;
  readonly badge: string;
  readonly modelId: string | null;
  readonly modelLabel: string;
  readonly serviceLabel: string | null;
  readonly costUsd: string | null;
  readonly inputTokens: number | null;
  readonly outputTokens: number | null;
  readonly totalTokens: number | null;
  readonly picture: ViewerPic;
}

function modelLabelsFor(
  modelId: string | null,
  models: readonly ImageEditModelOption[],
): { modelLabel: string; serviceLabel: string | null } {
  if (!modelId) return { modelLabel: "Auto model", serviceLabel: null };
  const found = models.find(item => item.id === modelId);
  if (found) return { modelLabel: found.label, serviceLabel: found.service };
  const colon = modelId.indexOf(":");
  const servicePrefix = colon > 0 ? modelId.slice(0, colon) : null;
  return {
    modelLabel: shortModelLabel(modelId) ?? modelId,
    serviceLabel: servicePrefix,
  };
}

function itemFromIteration(
  iteration: ImageIteration,
  models: readonly ImageEditModelOption[],
): MultiCompareItem {
  const { modelLabel, serviceLabel } = modelLabelsFor(iteration.model, models);
  return {
    key: iteration.key,
    fileId: iteration.fileId ?? iteration.viewerPic.file?.id ?? null,
    badge: iteration.badge,
    modelId: iteration.model,
    modelLabel,
    serviceLabel,
    costUsd: iteration.costUsd,
    inputTokens: iteration.inputTokens,
    outputTokens: iteration.outputTokens,
    totalTokens: iteration.totalTokens,
    picture: iteration.viewerPic,
  };
}

/// Resolves 2 or 3 `MultiCompareItem` entries either from a freshly completed multi-model batch
/// (hydrated with live `group` metadata as soon as the session refreshes) or from sibling versions
/// sharing a parent in `group`.
export function resolveMultiCompareItems(input: {
  readonly batch: readonly MultiBatchEntry[] | null;
  readonly group: IterationGroup | null;
  readonly activeIteration: ImageIteration | null;
  readonly models: readonly ImageEditModelOption[];
}): readonly MultiCompareItem[] {
  const { batch, group, activeIteration, models } = input;

  if (batch && batch.length >= 2) {
    return batch.slice(0, 3).map((entry, idx) => {
      const key = `file:${entry.file.id}`;
      const liveHit = group?.iterations.find(item => item.key === key) ?? null;
      if (liveHit) {
        return itemFromIteration(liveHit, models);
      }
      const { modelLabel, serviceLabel } = modelLabelsFor(entry.modelId, models);
      return {
        key,
        fileId: entry.file.id,
        badge: `v${idx + 1}`,
        modelId: entry.modelId,
        modelLabel,
        serviceLabel,
        costUsd: null,
        inputTokens: null,
        outputTokens: null,
        totalTokens: null,
        picture: { file: entry.file },
      };
    });
  }

  const siblings = siblingIterationsFor(group, activeIteration);
  if (siblings.length < 2) return [];
  return siblings.map(item => itemFromIteration(item, models));
}

function LinkZoomIcon({ linked }: { linked: boolean }) {
  return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M10 13a5 5 0 0 0 7.54.54l2.5-2.5a5 5 0 0 0-7.07-7.07l-1.5 1.5" />
    <path d="M14 11a5 5 0 0 0-7.54-.54l-2.5 2.5a5 5 0 0 0 7.07 7.07l1.5-1.5" />
    {!linked && <path d="M4 4l16 16" />}
  </svg>;
}

export function MultiModelCompareGrid({
  items,
  activeKey,
  syncZoom,
  onToggleSyncZoom,
  onUseItem,
  onExit,
  onContextMenu,
}: {
  items: readonly MultiCompareItem[];
  activeKey: string | null;
  syncZoom: boolean;
  onToggleSyncZoom(): void;
  onUseItem(item: MultiCompareItem): void;
  onExit(): void;
  onContextMenu?: (event: ReactMouseEvent, picture: ViewerPic) => void;
}) {
  const rootRef = useRef<HTMLDivElement>(null);
  const [maxZoomPct, setMaxZoomPct] = useState(100);

  useEffect(() => {
    const host = rootRef.current;
    if (!host) return;
    const readZoom = () => {
      let peak = 100;
      for (const card of host.querySelectorAll<HTMLElement>(".cc-multi-card")) {
        const pct = Number(card.dataset.zoomPct || "100");
        if (Number.isFinite(pct) && pct > peak) peak = pct;
      }
      setMaxZoomPct(peak);
    };
    readZoom();
    host.addEventListener("thingy:zoom", readZoom);
    return () => host.removeEventListener("thingy:zoom", readZoom);
  }, [items.length]);

  const resetAllZoom = () => {
    const host = rootRef.current;
    if (!host) return;
    for (const card of host.querySelectorAll<HTMLElement>(".cc-multi-card")) {
      card.dispatchEvent(new CustomEvent("thingy:zoom-reset"));
    }
  };

  return <div
    ref={rootRef}
    className="cc-multi"
    data-multi-count={items.length}
    role="region"
    aria-label={`Comparing ${items.length} models`}
  >
    <div className="cc-multi-toolbar">
      <span className="cc-multi-title">
        {syncZoom
          ? `Comparing ${items.length} models · ⌘+scroll zooms together`
          : `Comparing ${items.length} models`}
      </span>
      <div className="cc-multi-acts">
        {maxZoomPct > 100 && <button
          type="button"
          className="cc-multi-reset"
          aria-label={`Reset zoom from ${maxZoomPct}%`}
          title="Reset zoom to 100%"
          onClick={resetAllZoom}
        >{`${maxZoomPct}% · Reset`}</button>}
        <button
          type="button"
          className="cc-studio-icon-btn"
          data-studio="multi-sync-zoom"
          aria-label="Sync zoom across models"
          aria-pressed={syncZoom}
          title={syncZoom ? "Zoom and focus synced across all models" : "Sync zoom and focus across all models"}
          onClick={onToggleSyncZoom}
        ><LinkZoomIcon linked={syncZoom} /></button>
        <button
          type="button"
          className="cc-studio-icon-btn"
          data-studio="close-multi"
          aria-label="Exit model comparison"
          title="Return to single-stage editor"
          onClick={onExit}
        ><Icon name="x" size={12} /></button>
      </div>
    </div>

    <div className="cc-multi-grid" data-columns={items.length}>
      {items.map(item => {
        const isActive = item.key === activeKey;
        const usage = formatImageUsage(
          {
            costUsd: item.costUsd,
            totalTokens: item.totalTokens,
            inputTokens: item.inputTokens,
            outputTokens: item.outputTokens,
          },
          true,
        );
        const usageLabel = usage ? [usage.costText, usage.tokensText].filter(Boolean).join(" · ") : null;

        return <article
          key={item.key}
          className={`cc-multi-card${isActive ? " active" : ""}`}
          data-multi-key={item.key}
          data-multi-model={item.modelId ?? ""}
          aria-label={`${item.modelLabel} (${item.badge})`}
          onContextMenu={event => onContextMenu?.(event, item.picture)}
        >
          <header className="cc-multi-head">
            <div className="cc-multi-id">
              <Badge id={item.modelId ?? ""} />
              <div className="cc-multi-names">
                <strong className="cc-multi-name" title={item.modelId ?? item.modelLabel}>{item.modelLabel}</strong>
                {item.serviceLabel && <small className="cc-multi-svc">{item.serviceLabel}</small>}
              </div>
            </div>
            <div className="cc-multi-meta">
              {usageLabel && <span className="cc-multi-usage" title={usage?.title}>{usageLabel}</span>}
              <span className="cc-multi-badge">{item.badge}</span>
            </div>
          </header>

          <div className="cc-multi-pic">
            <ViewerImage key={`multi:${item.key}`} picture={item.picture} />
          </div>

          <footer className="cc-multi-foot">
            <button
              type="button"
              className={isActive ? "dbtn pri cc-multi-use" : "dbtn cc-multi-use"}
              data-multi-use={item.fileId ?? item.key}
              title={`Select ${item.modelLabel} (${item.badge}) for further editing`}
              onClick={() => onUseItem(item)}
            >Use this</button>
          </footer>
        </article>;
      })}
    </div>
  </div>;
}

// Intent-based 1-click quick actions for Image Studio (marked-area and whole-image operations).
import {
  EMPTY_HIGHLIGHTS, MAX_EDIT_BOXES, REGION_COLORS,
  clampHistoryToCropLimit, clampUnit, collectEditBoxes, computeCropBoxLimit,
  distinctBrushColors, hasAnyAnnotations, prepareDirectImageEdit,
  type EditResolution, type EditScope, type HighlightHistory,
  type ImageEditModelOption, type PreparedDirectEdit, type RegionColorId,
} from "./image-edits-state.ts";

export type MarkedQuickActionId = "remove_marked" | "fix_detail";
export type WholeQuickActionId = "remove_bg" | "enhance";
export type ImageQuickActionId = MarkedQuickActionId | WholeQuickActionId;

export type ImageQuickAction =
  | {
      readonly kind: "marked";
      readonly id: MarkedQuickActionId;
      readonly label: string;
      readonly title: string;
      readonly scopeOverride: "lock" | "crop";
      readonly instruction: string;
      readonly chatSummary: string;
    }
  | {
      readonly kind: "whole";
      readonly id: WholeQuickActionId;
      readonly label: string;
      readonly title: string;
      readonly scopeOverride: "full";
      readonly instruction: string;
      readonly chatSummary: string;
    };

export const MARKED_QUICK_ACTIONS: readonly Extract<ImageQuickAction, { kind: "marked" }>[] = [
  {
    kind: "marked",
    id: "remove_marked",
    label: "Remove",
    title: "Remove marked object (Lock rest)",
    scopeOverride: "lock",
    instruction: "remove the marked object completely and reconstruct the background to match surrounding textures, perspective, and lighting",
    chatSummary: "Remove marked object",
  },
  {
    kind: "marked",
    id: "fix_detail",
    label: "Fix detail",
    title: "Sharpen and restore detail in marked area (Crop)",
    scopeOverride: "crop",
    instruction: "sharpen and restore crisp natural details, clean edges, and realistic surface texture inside this area",
    chatSummary: "Fix detail in marked area",
  },
];

export const WHOLE_QUICK_ACTIONS: readonly Extract<ImageQuickAction, { kind: "whole" }>[] = [
  {
    kind: "whole",
    id: "remove_bg",
    label: "Remove BG",
    title: "Isolate subject on a clean studio backdrop",
    scopeOverride: "full",
    instruction: "isolate the main foreground subject and replace the background with a clean solid neutral studio backdrop while keeping exact subject edges, hair, and lighting",
    chatSummary: "Remove background",
  },
  {
    kind: "whole",
    id: "enhance",
    label: "Enhance",
    title: "Enhance clarity, texture, and lighting detail",
    scopeOverride: "full",
    instruction: "increase clarity, fine surface texture, natural lighting balance, and crisp high-resolution detail while keeping the exact composition, colors, and subjects unchanged",
    chatSummary: "Enhance image detail",
  },
];

export function quickActionsForMarks(hasMarks: boolean): readonly ImageQuickAction[] {
  return hasMarks ? MARKED_QUICK_ACTIONS : WHOLE_QUICK_ACTIONS;
}

export interface ImageQuickActionsProps {
  readonly hasMarks: boolean;
  readonly disabled: boolean;
  readonly onSelect: (action: ImageQuickAction) => void;
}

export function ImageQuickActions({
  hasMarks,
  disabled,
  onSelect,
}: ImageQuickActionsProps) {
  const actions = quickActionsForMarks(hasMarks);

  return <div
    className="cc-iedit-qactions"
    role="group"
    aria-label="Quick actions"
    data-quick-mode={hasMarks ? "marked" : "whole"}
  >
    <span className="cc-iedit-qlabel" aria-hidden="true">
      {hasMarks ? "Marked" : "Quick"}
    </span>
    {actions.map(action => <button
      key={action.id}
      type="button"
      className="cc-iedit-qchip"
      data-quick-action={action.id}
      disabled={disabled}
      title={action.title}
      onClick={() => onSelect(action)}
    >
      <QuickActionIcon id={action.id} />
      <span>{action.label}</span>
    </button>)}
  </div>;
}

export interface QuickActionFlightChip {
  readonly key: string;
  readonly label: string;
  readonly colorStroke: string | null;
  readonly text: string;
}

export interface QuickActionBuildInput {
  readonly action: ImageQuickAction;
  readonly history: HighlightHistory;
  readonly activeModel: ImageEditModelOption;
  readonly baseSize: { readonly width: number; readonly height: number } | null;
  readonly chosenModel: string | null;
  readonly resolution: EditResolution | null;
  readonly mentionTag: string | null;
  readonly referenceMentionTag: string | null;
  readonly hasReference: boolean;
}

export type QuickActionBuildResult =
  | {
      readonly ok: true;
      readonly scope: EditScope;
      readonly runHistory: HighlightHistory;
      readonly prepared: PreparedDirectEdit;
      readonly chips: readonly QuickActionFlightChip[];
      readonly lockedBoxes: readonly {
        readonly left: number;
        readonly top: number;
        readonly width: number;
        readonly height: number;
      }[];
    }
  | {
      readonly ok: false;
      readonly error: string;
    };

/// Builds the direct `edit_image` payload and in-flight UI chips for a 1-click quick action
/// without mutating the caller's draft notes or scope toggle.
export function buildQuickActionEdit(input: QuickActionBuildInput): QuickActionBuildResult {
  const chosenRes = input.resolution !== null && input.activeModel.resolutions.includes(input.resolution)
    ? input.resolution
    : null;

  if (input.action.kind === "whole") {
    const preparedPrompt = prepareDirectImageEdit({
      mentionTag: input.mentionTag,
      referenceMentionTag: input.referenceMentionTag,
      hasReference: input.hasReference,
      overallNote: input.action.instruction,
      history: EMPTY_HIGHLIGHTS,
      model: input.chosenModel,
      lockPixels: false,
      crop: false,
      resolution: chosenRes,
    });
    const preparedSummary = prepareDirectImageEdit({
      mentionTag: input.mentionTag,
      referenceMentionTag: input.referenceMentionTag,
      hasReference: input.hasReference,
      overallNote: input.action.chatSummary,
      history: EMPTY_HIGHLIGHTS,
      model: input.chosenModel,
      lockPixels: false,
      crop: false,
      resolution: chosenRes,
    });

    return {
      ok: true,
      scope: "full",
      runHistory: EMPTY_HIGHLIGHTS,
      prepared: {
        ...preparedPrompt,
        userMessage: preparedSummary.userMessage,
      },
      chips: [{
        key: `quick:${input.action.id}`,
        label: "Whole",
        colorStroke: null,
        text: input.action.chatSummary,
      }],
      lockedBoxes: [],
    };
  }

  if (!hasAnyAnnotations(input.history)) {
    return { ok: false, error: "Mark an area on the picture first." };
  }

  const scope = input.action.scopeOverride;
  const cropLimit = scope === "crop" && input.baseSize !== null
    ? computeCropBoxLimit(input.activeModel, input.baseSize.width, input.baseSize.height, "crop")
    : null;
  const runHistory = cropLimit !== null
    ? clampHistoryToCropLimit(input.history, cropLimit)
    : input.history;

  const boxes = collectEditBoxes(runHistory);
  if (boxes.length === 0) {
    return { ok: false, error: "Mark an area on the picture first." };
  }

  if (boxes.length > MAX_EDIT_BOXES) {
    return {
      ok: false,
      error: `Lock unmarked pixels supports up to ${MAX_EDIT_BOXES} marked boxes (${boxes.length} marked).`,
    };
  }

  const instruction = input.action.instruction;
  const chatSummary = input.action.chatSummary;
  const promptBrushNotes: Partial<Record<RegionColorId, string>> = { ...runHistory.brushNotes };
  const summaryBrushNotes: Partial<Record<RegionColorId, string>> = { ...runHistory.brushNotes };

  for (const mark of runHistory.marks) {
    promptBrushNotes[mark.color.id] = instruction;
    summaryBrushNotes[mark.color.id] = chatSummary;
  }

  const promptHistory: HighlightHistory = {
    ...runHistory,
    regions: runHistory.regions.map(region => ({ ...region, note: instruction })),
    brushNotes: promptBrushNotes,
  };
  const summaryHistory: HighlightHistory = {
    ...runHistory,
    regions: runHistory.regions.map(region => ({ ...region, note: chatSummary })),
    brushNotes: summaryBrushNotes,
  };

  const crop = scope === "crop";
  const preparedPrompt = prepareDirectImageEdit({
    mentionTag: input.mentionTag,
    referenceMentionTag: input.referenceMentionTag,
    hasReference: input.hasReference,
    overallNote: instruction,
    history: promptHistory,
    model: input.chosenModel,
    lockPixels: true,
    crop,
    resolution: chosenRes,
  });
  const preparedSummary = prepareDirectImageEdit({
    mentionTag: input.mentionTag,
    referenceMentionTag: input.referenceMentionTag,
    hasReference: input.hasReference,
    overallNote: chatSummary,
    history: summaryHistory,
    model: input.chosenModel,
    lockPixels: true,
    crop,
    resolution: chosenRes,
  });

  let modelPrompt = preparedPrompt.modelPrompt;
  if (!modelPrompt.includes(instruction)) {
    const leadColor = runHistory.marks[0]?.color ?? REGION_COLORS[0];
    const keepLine = "Keep everything outside the marked regions identical to image 1.";
    const stepLine = `- Inside the ${leadColor.promptWord} marked area in image 2: ${instruction}`;
    modelPrompt = modelPrompt.includes(keepLine)
      ? modelPrompt.replace(keepLine, `${stepLine}\n${keepLine}`)
      : `${modelPrompt}\n${stepLine}`;
  }

  let userMessage = preparedSummary.userMessage;
  if (!userMessage.includes(chatSummary)) {
    const leadColor = runHistory.marks[0]?.color ?? REGION_COLORS[0];
    const summaryLine = `- ${leadColor.label} box: ${chatSummary}`;
    userMessage = userMessage.length > 0 ? `${userMessage}\n${summaryLine}` : summaryLine;
  }

  const brushColors = distinctBrushColors(runHistory.marks);
  const targetChips: QuickActionFlightChip[] = [
    ...runHistory.regions.map(region => ({
      key: `r:${region.id}`,
      label: region.color.label,
      colorStroke: region.color.stroke,
      text: chatSummary,
    })),
    ...brushColors.map(color => ({
      key: `b:${color.id}`,
      label: `${color.label} brush`,
      colorStroke: color.stroke,
      text: chatSummary,
    })),
  ];
  const chips: readonly QuickActionFlightChip[] = targetChips.length > 0
    ? targetChips
    : [{
        key: `quick:${input.action.id}`,
        label: runHistory.marks[0]?.color.label ?? input.action.label,
        colorStroke: runHistory.marks[0]?.color.stroke ?? null,
        text: chatSummary,
      }];

  const lockedBoxes = preparedPrompt.editBoxes.map(box => ({
    left: clampUnit(box.xmin / 1000),
    top: clampUnit(box.ymin / 1000),
    width: clampUnit((box.xmax - box.xmin) / 1000),
    height: clampUnit((box.ymax - box.ymin) / 1000),
  }));

  return {
    ok: true,
    scope,
    runHistory,
    prepared: {
      ...preparedPrompt,
      modelPrompt,
      userMessage,
    },
    chips,
    lockedBoxes,
  };
}

function QuickActionIcon({ id }: { readonly id: ImageQuickActionId }) {
  switch (id) {
    case "remove_marked":
      return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M4 8V6a2 2 0 0 1 2-2h2M16 4h2a2 2 0 0 1 2 2v2M20 16v2a2 2 0 0 1-2 2h-2M8 20H6a2 2 0 0 1-2-2v-2" />
        <path d="m9.5 9.5 5 5m0-5-5 5" />
      </svg>;
    case "fix_detail":
      return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M4 8V6a2 2 0 0 1 2-2h2M16 4h2a2 2 0 0 1 2 2v2M20 16v2a2 2 0 0 1-2 2h-2M8 20H6a2 2 0 0 1-2-2v-2" />
        <path d="m12 7.5 1.3 3.2 3.2 1.3-3.2 1.3-1.3 3.2-1.3-3.2-3.2-1.3 3.2-1.3z" />
      </svg>;
    case "remove_bg":
      return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <rect x="3" y="3" width="18" height="18" rx="3" strokeDasharray="3 2.5" />
        <circle cx="12" cy="9.5" r="2.8" />
        <path d="M7.2 19c0-2.5 2.1-4.3 4.8-4.3s4.8 1.8 4.8 4.3" />
      </svg>;
    case "enhance":
      return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="m11 3 1.8 4.7 4.7 1.8-4.7 1.8L11 16l-1.8-4.7-4.7-1.8 4.7-1.8z" />
        <path d="m18.5 14.5.9 2.1 2.1.9-2.1.9-.9 2.1-.9-2.1-2.1-.9 2.1-.9z" />
      </svg>;
  }
}

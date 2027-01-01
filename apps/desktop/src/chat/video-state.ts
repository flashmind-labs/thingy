// What a `video_gen` call asked for and got, as its card and player say it.
import { duration } from "./turn-format.ts";
import { formatImageUsage } from "./image-edits-state.ts";
import { VALUE_MAX } from "./step-details-state.ts";
import { argumentObject, cut } from "./tools.ts";

export const VIDEO_TOOL = "video_gen";
/// The action its approval card names.
export const VIDEO_ACTION = "make a video";
/// The most of a refusal a card shows.
const REASON_MAX = 240;

/// What a call cost: billed by the service, estimated by the server, or as its approval card said.
export type VideoCost = { kind: "charged" | "estimated"; usd: string } | { kind: "asked"; text: string };

export interface VideoInfo {
  name: string | null;
  prompt: string | null;
  model: string | null;
  seconds: number | null;
  resolution: string | null;
  aspect: string | null;
  sound: boolean | null;
  cost: VideoCost | null;
  totalTokens: number | null;
  inputTokens: number | null;
  outputTokens: number | null;
  /// How long making it took, known only for a call watched here.
  tookMs: number | null;
}

/// What this window saw of a call that history does not keep.
export interface VideoSeen { since: number | null; tookMs: number | null; asked: string | null }

/// A call that has no video to show yet, or never will.
export interface VideoCard {
  call: string;
  info: VideoInfo;
  state: { kind: "making"; since: number | null } | { kind: "failed"; reason: string };
}

export const failureReason = (output: string) => cut(output.trim(), REASON_MAX);

const text = (value: unknown) => typeof value === "string" && value.trim() ? value : null;
const count = (value: unknown) => typeof value === "number" && Number.isSafeInteger(value) && value > 0 ? value : null;
const usd = (value: unknown) => typeof value === "string" && /^\d+(?:\.\d+)?$/.test(value) ? value : null;

export function videoInfo(args: string | null, output: string | null, seen: VideoSeen | null): VideoInfo {
  const asked = argumentObject(args) ?? {}, made = argumentObject(output) ?? {};
  const charged = usd(made.cost_usd), estimated = usd(made.estimated_cost_usd);
  const cost: VideoCost | null = charged !== null ? { kind: "charged", usd: charged }
    : estimated !== null ? { kind: "estimated", usd: estimated }
    : seen?.asked ? { kind: "asked", text: seen.asked } : null;

  return {
    name: text(asked.name),
    // The server keeps only the start of a long one.
    prompt: text(asked.prompt) && cut(String(asked.prompt), VALUE_MAX),
    model: text(made.model) ?? text(asked.model),
    seconds: count(asked.seconds),
    resolution: text(asked.resolution),
    aspect: text(asked.aspect_ratio),
    sound: typeof asked.sound === "boolean" ? asked.sound : null,
    cost,
    totalTokens: count(made.total_tokens),
    inputTokens: count(made.input_tokens),
    outputTokens: count(made.output_tokens),
    tookMs: seen?.tookMs ?? null,
  };
}

/// Width over height of `aspect`, such as `16:9`; widescreen when it does not say.
export function aspectOf(aspect: string | null): number {
  const found = /^(\d{1,2}):(\d{1,2})$/.exec(aspect ?? "");
  const ratio = found ? Number(found[1]) / Number(found[2]) : 0;
  return ratio > 0 && Number.isFinite(ratio) ? ratio : 16 / 9;
}

/// The footer's facts, in order. `picture` and `seconds` are what the file itself says, once read.
export function videoFacts(info: VideoInfo, picture: string | null = null, seconds: number | null = null): string[] {
  const length = seconds ?? info.seconds;
  const billed = info.cost?.kind === "asked" ? null : info.cost?.usd ?? null;
  const usage = formatImageUsage({ costUsd: billed, totalTokens: info.totalTokens });
  const split = [info.inputTokens !== null ? `${info.inputTokens.toLocaleString("en-US")} in` : null, info.outputTokens !== null ? `${info.outputTokens.toLocaleString("en-US")} out` : null].filter(Boolean).join(", ");
  const cost = info.cost === null ? null
    : info.cost.kind === "asked" ? info.cost.text
    : info.cost.kind === "estimated" ? `about ${usage?.costText}` : usage?.costText ?? null;

  return [
    info.model,
    length === null ? null : `${Math.round(length)} s`,
    picture ?? info.resolution,
    info.aspect,
    info.sound === null ? null : info.sound ? "with sound" : "no sound",
    cost,
    usage?.tokensText ? `${usage.tokensText}${split ? ` (${split})` : ""}` : null,
    info.tookMs === null ? null : `made in ${duration(info.tookMs)}`,
  ].filter((fact): fact is string => !!fact);
}

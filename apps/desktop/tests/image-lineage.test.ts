import test from "node:test";
import assert from "node:assert/strict";
import { JSDOM } from "jsdom";
import { distinctBrushColors, type ImageIteration, type IterationGroup } from "../src/chat/image-edits-state.ts";
import {
  HIDDEN_VERSIONS_KEY, STARRED_VERSIONS_KEY,
  branchParentBadge, hideVersion, iterationPrefs, reconstructIterationDraft,
  syncIterationPrefs, toggleStarVersion, unhideGroupVersions, visibleGroupIterations,
} from "../src/chat/image-lineage.ts";

const { window } = new JSDOM("", { url: "https://thingy.local/" });
Object.assign(globalThis, { localStorage: window.localStorage });

function makeIteration(overrides: Partial<ImageIteration> & Pick<ImageIteration, "key" | "step" | "badge">): ImageIteration {
  return {
    costUsd: null,
    inputTokens: null,
    outputTokens: null,
    totalTokens: null,
    name: `${overrides.badge}.png`,
    prompt: "",
    model: "google:gemini-nano-banana-3",
    lockedPixels: false,
    cropEdit: false,
    size: null,
    editBoxes: [],
    editPolygons: [],
    expandPadding: null,
    parentKey: null,
    fileId: overrides.key.startsWith("file:") ? overrides.key.slice(5) : null,
    viewerPic: { url: "data:image/png;base64,AA==", saves: true, name: `${overrides.badge}.png` },
    ...overrides,
  };
}

test("branchParentBadge returns parent badge only when an iteration branches from an earlier version", () => {
  const orig = makeIteration({ key: "file:orig", step: 0, badge: "Original", model: null, parentKey: null });
  const v1 = makeIteration({ key: "file:v1", step: 1, badge: "v1", parentKey: "file:orig" });
  const v2Linear = makeIteration({ key: "file:v2", step: 2, badge: "v2", parentKey: "file:v1" });
  const v3BranchedFromOrig = makeIteration({ key: "file:v3", step: 3, badge: "v3", parentKey: "file:orig" });
  const v4BranchedFromV1 = makeIteration({ key: "file:v4", step: 4, badge: "v4", parentKey: "file:v1" });
  const group: IterationGroup = {
    rootKey: "file:orig",
    iterations: [orig, v1, v2Linear, v3BranchedFromOrig, v4BranchedFromV1],
  };

  assert.equal(branchParentBadge(group, 0), null);
  assert.equal(branchParentBadge(group, 1), null);
  assert.equal(branchParentBadge(group, 2), null);
  assert.equal(branchParentBadge(group, 3), "Original");
  assert.equal(branchParentBadge(group, 4), "v1");
});

test("reconstructIterationDraft rebuilds colored boxes, crop boxes, brush highlights, and whole-image prompts", () => {
  const orig = makeIteration({
    key: "file:orig",
    step: 0,
    badge: "Original",
    model: null,
    parentKey: null,
    prompt: "Here is my cabin photo",
  });
  assert.equal(reconstructIterationDraft(orig), null);

  const lockedBoxes = makeIteration({
    key: "file:v2",
    step: 2,
    badge: "v2",
    parentKey: "file:v1",
    lockedPixels: true,
    cropEdit: false,
    editBoxes: [
      { ymin: 200, xmin: 100, ymax: 600, xmax: 500 },
      { ymin: 650, xmin: 700, ymax: 850, xmax: 900 },
    ],
    prompt: [
      "Use image 1 as the clean base image and image 2 only as a visual location guide showing colored boxes or highlights.",
      "- Inside the red box in image 2 [200, 100, 600, 500]: Add warm lantern glow",
      "- Inside the blue box in image 2 [650, 700, 850, 900]: Add pine tree",
      "Keep everything outside the marked regions identical to image 1.",
    ].join("\n"),
  });
  const lockedDraft = reconstructIterationDraft(lockedBoxes);
  assert.ok(lockedDraft);
  assert.equal(lockedDraft.scope, "lock");
  assert.equal(lockedDraft.wholeNote, "");
  assert.equal(lockedDraft.history.regions.length, 2);
  assert.deepEqual(
    lockedDraft.history.regions.map(r => ({
      color: r.color.id,
      left: r.left,
      top: r.top,
      width: r.width,
      height: r.height,
      note: r.note,
    })),
    [
      { color: "red", left: 0.1, top: 0.2, width: 0.4, height: 0.4, note: "Add warm lantern glow" },
      { color: "blue", left: 0.7, top: 0.65, width: 0.2, height: 0.2, note: "Add pine tree" },
    ],
  );

  const cropWithBrush = makeIteration({
    key: "file:v3",
    step: 3,
    badge: "v3",
    parentKey: "file:v2",
    lockedPixels: true,
    cropEdit: true,
    editBoxes: [
      { ymin: 150, xmin: 250, ymax: 450, xmax: 550 },
      { ymin: 500, xmin: 300, ymax: 700, xmax: 600 },
    ],
    prompt: [
      "Use image 1 as the clean base image and image 2 only as a visual location guide showing colored boxes or highlights.",
      "- Inside the green box in image 2: Sharpen roof shingles",
      "- Inside the yellow highlight in image 2: Brighten snow path",
      "Keep everything outside the marked regions identical to image 1.",
    ].join("\n"),
  });
  const cropDraft = reconstructIterationDraft(cropWithBrush);
  assert.ok(cropDraft);
  assert.equal(cropDraft.scope, "crop");
  assert.equal(cropDraft.history.regions.length, 1);
  assert.equal(cropDraft.history.regions[0]?.color.id, "green");
  assert.equal(cropDraft.history.regions[0]?.left, 0.25);
  assert.equal(cropDraft.history.regions[0]?.top, 0.15);
  assert.equal(cropDraft.history.regions[0]?.note, "Sharpen roof shingles");
  assert.equal(cropDraft.history.brushNotes.yellow, "Brighten snow path");
  assert.deepEqual(distinctBrushColors(cropDraft.history.marks).map(c => c.id), ["yellow"]);

  const wholeEdit = makeIteration({
    key: "file:v1",
    step: 1,
    badge: "v1",
    parentKey: "file:orig",
    prompt: "Edit image 1 (using image 2 as the side-by-side reference image when relevant): Apply the golden hour palette\nKeep all unrequested details, composition, and subjects identical to image 1.",
  });
  const wholeDraft = reconstructIterationDraft(wholeEdit);
  assert.ok(wholeDraft);
  assert.equal(wholeDraft.scope, "full");
  assert.equal(wholeDraft.wholeNote, "Apply the golden hour palette");
  assert.equal(wholeDraft.history.regions.length, 0);
  assert.equal(wholeDraft.history.marks.length, 0);
});

test("iteration preferences persist stars and hidden versions while protecting Original and the last visible version", () => {
  window.localStorage.clear();
  syncIterationPrefs();

  const orig = makeIteration({ key: "file:orig", step: 0, badge: "Original", model: null, parentKey: null });
  const v1 = makeIteration({ key: "file:v1", step: 1, badge: "v1", parentKey: "file:orig" });
  const v2 = makeIteration({ key: "file:v2", step: 2, badge: "v2", parentKey: "file:v1" });
  const userGroup: IterationGroup = { rootKey: "file:orig", iterations: [orig, v1, v2] };

  assert.equal(toggleStarVersion("file:v2"), true);
  assert.equal(iterationPrefs.getState().starred.has("file:v2"), true);
  assert.deepEqual(JSON.parse(window.localStorage.getItem(STARRED_VERSIONS_KEY) ?? "[]"), ["file:v2"]);
  assert.equal(toggleStarVersion("file:v2"), false);
  assert.equal(iterationPrefs.getState().starred.has("file:v2"), false);

  // Never allow hiding Original.
  assert.equal(hideVersion("file:orig", userGroup), false);
  assert.equal(hideVersion("turn:0:pic:1"), false);
  assert.equal(iterationPrefs.getState().hidden.size, 0);

  // Hiding v1 succeeds and persists; Original + v2 stay visible.
  assert.equal(hideVersion("file:v1", userGroup), true);
  assert.deepEqual(JSON.parse(window.localStorage.getItem(HIDDEN_VERSIONS_KEY) ?? "[]"), ["file:v1"]);
  assert.deepEqual(
    visibleGroupIterations(userGroup, iterationPrefs.getState().hidden).visible.map(v => v.item.badge),
    ["Original", "v2"],
  );

  // In a generated-only group without Original, never allow hiding the sole remaining visible version.
  const gen1 = makeIteration({ key: "file:gen1", step: 0, badge: "v1", parentKey: null });
  const gen2 = makeIteration({ key: "file:gen2", step: 1, badge: "v2", parentKey: "file:gen1" });
  const genGroup: IterationGroup = { rootKey: "file:gen1", iterations: [gen1, gen2] };
  assert.equal(hideVersion("file:gen1", genGroup), true);
  assert.equal(hideVersion("file:gen2", genGroup), false);
  assert.deepEqual(
    visibleGroupIterations(genGroup, iterationPrefs.getState().hidden).visible.map(v => v.item.badge),
    ["v2"],
  );

  // Unhiding userGroup restores file:v1 while leaving genGroup's hidden version untouched.
  unhideGroupVersions(userGroup.iterations.map(it => it.key));
  assert.equal(iterationPrefs.getState().hidden.has("file:v1"), false);
  assert.equal(iterationPrefs.getState().hidden.has("file:gen1"), true);
});

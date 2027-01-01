import test from "node:test";
import assert from "node:assert/strict";
import { JSDOM } from "jsdom";
import {
  analyzeIterations, distinctBrushColors, parseGeneratedMeta,
  type ChatPictureEntry, type ImageIteration, type IterationGroup,
} from "../src/chat/image-edits-state.ts";
import {
  HIDDEN_VERSIONS_KEY, STARRED_VERSIONS_KEY,
  branchParentBadge, hideVersion, iterationPrefs, reconstructIterationDraft,
  syncIterationPrefs, toggleStarVersion, unhideGroupVersions, visibleGroupIterations,
} from "../src/chat/image-lineage.ts";
import {
  buildZipArchive, computeCrc32, deduplicateZipNames, readZipArchive,
} from "../src/chat/zip.ts";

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

test("parseGeneratedMeta and analyzeIterations reconstruct Original -> v1 lineage for read_file agent edits", () => {
  const meta = parseGeneratedMeta({
    prompt: "Remove the tattoo on the wrist",
    model: "venice:muse-image-2-edit",
    cost_usd: "0.02",
    sources: [{ file_id: "f-orig" }],
    source_files: [{ id: "f-orig", name: "IMG_0042.jpg", mime: "image/jpeg", size: 51000 }],
    locked_pixels: true,
    crop_edit: true,
    size: "1K",
    edit_boxes: [{ ymin: 410, xmin: 620, ymax: 580, xmax: 790 }],
    edit_polygons: [{ points: [{ x: 620, y: 410 }, { x: 790, y: 410 }, { x: 700, y: 580 }] }],
    expand_padding: null,
  });
  assert.ok(meta);
  assert.equal(meta.cropEdit, true);
  assert.equal(meta.size, "1K");
  assert.deepEqual(meta.editBoxes, [{ ymin: 410, xmin: 620, ymax: 580, xmax: 790 }]);
  assert.equal(meta.editPolygons.length, 1);
  assert.deepEqual(meta.sourceFiles, [{ id: "f-orig", name: "IMG_0042.jpg", mime: "image/jpeg", size: 51000 }]);

  const entries: ChatPictureEntry[] = [{
    kind: "generated",
    file: { id: "f-edited", name: "wrist-clean.jpg", mime: "image/jpeg", size: 52000 },
    caption: "",
    turnIndex: 1,
    prompt: meta.prompt,
    costUsd: meta.costUsd,
    inputTokens: meta.inputTokens,
    outputTokens: meta.outputTokens,
    totalTokens: meta.totalTokens,
    model: meta.model,
    lockedPixels: meta.lockedPixels,
    cropEdit: meta.cropEdit,
    size: meta.size,
    editBoxes: meta.editBoxes,
    editPolygons: meta.editPolygons,
    expandPadding: meta.expandPadding,
    sources: meta.sources,
    sourceFiles: meta.sourceFiles,
  }];

  const { groups } = analyzeIterations(entries);
  assert.equal(groups.length, 1);
  assert.equal(groups[0].rootKey, "file:f-orig");
  assert.deepEqual(
    groups[0].iterations.map(it => ({
      key: it.key,
      badge: it.badge,
      name: it.name,
      parentKey: it.parentKey,
      cropEdit: it.cropEdit,
      boxCount: it.editBoxes.length,
    })),
    [
      {
        key: "file:f-orig",
        badge: "Original",
        name: "IMG_0042.jpg",
        parentKey: null,
        cropEdit: false,
        boxCount: 0,
      },
      {
        key: "file:f-edited",
        badge: "v1",
        name: "wrist-clean.jpg",
        parentKey: "file:f-orig",
        cropEdit: true,
        boxCount: 1,
      },
    ],
  );

  // Reconstructing draft from agent v1 reloads both box and polygon regions onto Original with Crop scope.
  const draft = reconstructIterationDraft(groups[0].iterations[1]);
  assert.ok(draft);
  assert.equal(draft.scope, "crop");
  assert.equal(draft.history.regions.length, 2);
  assert.equal(draft.history.regions[0]?.note, "Remove the tattoo on the wrist");
  assert.equal(draft.history.regions[0]?.left, 0.62);
  assert.equal(draft.history.regions[0]?.top, 0.41);
  assert.ok(draft.history.regions[1]?.points && draft.history.regions[1].points.length === 3);
});

test("buildZipArchive writes valid PKZIP headers, IEEE CRC32, deduplicated filenames, and round-trips bytes", () => {
  const checkBytes = new TextEncoder().encode("123456789");
  assert.equal(computeCrc32(checkBytes), 0xcbf43926);

  assert.deepEqual(
    deduplicateZipNames(["wrist.jpg", "../wrist.jpg", "WRIST.JPG", "unique.png"]),
    ["01-wrist.jpg", "02-wrist.jpg", "03-WRIST.JPG", "unique.png"],
  );

  const imgOne = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x01, 0x02, 0x03]);
  const imgTwo = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x10, 0x20]);
  const imgThree = new Uint8Array([0x52, 0x49, 0x46, 0x46, 0x99]);

  const zip = buildZipArchive([
    { name: "edited.png", data: imgOne },
    { name: "edited.png", data: imgTwo },
    { name: "wrist-final.webp", data: imgThree },
  ]);

  const view = new DataView(zip.buffer, zip.byteOffset, zip.byteLength);
  assert.equal(view.getUint32(0, true), 0x04034b50);
  assert.equal(view.getUint32(zip.byteLength - 22, true), 0x06054b50);

  const extracted = readZipArchive(zip);
  assert.deepEqual(extracted.map(item => item.name), [
    "01-edited.png",
    "02-edited.png",
    "wrist-final.webp",
  ]);
  assert.deepEqual(Array.from(extracted[0].data), Array.from(imgOne));
  assert.deepEqual(Array.from(extracted[1].data), Array.from(imgTwo));
  assert.deepEqual(Array.from(extracted[2].data), Array.from(imgThree));
});

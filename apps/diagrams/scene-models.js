// The GLB files a 3D scene shows: read, placed, and drawn layer by layer.
import {
  AdditiveBlending, Box3, Color, Group, LineBasicMaterial, PointsMaterial, Points,
  Texture, Vector3,
} from "three";
import { LineMaterial } from "three/examples/jsm/lines/LineMaterial.js";
import { LineSegments2 } from "three/examples/jsm/lines/LineSegments2.js";
import { LineSegmentsGeometry } from "three/examples/jsm/lines/LineSegmentsGeometry.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { clone } from "three/examples/jsm/utils/SkeletonUtils.js";

const UNREADABLE = "Could not read this model.";
const COMPRESSED = "This model is compressed in a way the app cannot read.";
/// Their decoders need WebAssembly, which the scene's content policy refuses.
const COMPRESSIONS = ["KHR_draco_mesh_compression", "EXT_meshopt_compression", "KHR_meshopt_compression"];
const POINT_SIZE = 3;

const clamp = (value, low, high) => Math.min(high, Math.max(low, value));
const within = (value, low, high, fallback) => typeof value === "number" && Number.isFinite(value) ? clamp(value, low, high) : fallback;

function header(bytes) {
  const view = new DataView(bytes);
  if (view.getUint32(0, true) !== 0x46546c67) throw new Error("not a GLB");
  return JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 20, view.getUint32(12, true))));
}

/// Pictures decode from their own bytes: three's loader fetches a blob: URL, which the content
/// policy refuses. The side panel's viewer (model3d.ts in the desktop) does the same; the web
/// image is built with only this folder's assets, so the two share no code.
function bitmaps(parser) {
  const own = parser.loadImageSource.bind(parser);

  parser.loadImageSource = (index, loader) => {
    const image = parser.json.images[index];
    if (image.bufferView === undefined) return own(index, loader);
    if (index in parser.sourceCache) return parser.sourceCache[index].then(texture => texture.clone());

    return parser.sourceCache[index] = parser.getDependency("bufferView", image.bufferView)
      .then(view => createImageBitmap(new Blob([view], { type: image.mimeType }), { premultiplyAlpha: "none" }))
      .then(bitmap => {
        const texture = new Texture(bitmap);
        texture.userData.mimeType = image.mimeType;
        texture.needsUpdate = true;
        return texture;
      });
  };
  return { name: "thingy_bitmaps" };
}

/// Reads a GLB; it throws what the user is told.
export async function parse(bytes) {
  let compressed = false;

  try {
    compressed = (header(bytes).extensionsRequired ?? []).some(name => COMPRESSIONS.includes(name));

    if (!compressed) {
      const { scene, animations } = await new GLTFLoader().register(bitmaps).parseAsync(bytes, "");
      return { root: scene, clips: animations };
    }
  } catch {
    throw new Error(UNREADABLE);
  }

  throw new Error(COMPRESSED);
}

/// The pairs of points a line object joins, with a color each when it has them.
function segments(object) {
  const { index, attributes: { position, color } } = object.geometry;
  const count = index ? index.count : position.count;
  const vertex = at => index ? index.getX(at) : at;
  const pairs = object.isLineSegments ? count >> 1 : object.isLineLoop ? count : Math.max(0, count - 1);
  const step = object.isLineSegments ? 2 : 1;
  const places = new Float32Array(pairs * 6), colors = color ? new Float32Array(pairs * 6) : null;

  for (let pair = 0; pair < pairs; pair++) {
    for (let end = 0; end < 2; end++) {
      const from = vertex((pair * step + end) % count), to = (pair * 2 + end) * 3;
      places[to] = position.getX(from); places[to + 1] = position.getY(from); places[to + 2] = position.getZ(from);

      if (colors) { colors[to] = color.getX(from); colors[to + 1] = color.getY(from); colors[to + 2] = color.getZ(from); }
    }
  }
  return { places, colors, pairs };
}

const segmentCount = object => {
  const count = object.geometry.index?.count ?? object.geometry.attributes.position.count;
  return object.isLineSegments ? count >> 1 : object.isLineLoop ? count : Math.max(0, count - 1);
};

function wideLines({ places, colors }, material) {
  const geometry = new LineSegmentsGeometry().setPositions(places);
  if (colors && material.vertexColors) geometry.setColors(colors);
  return new LineSegments2(geometry, material);
}

/// Points as shaded balls, or as a soft light around them.
function pointMaterial(settings, soft) {
  const material = new PointsMaterial({ sizeAttenuation: false, ...settings });

  material.onBeforeCompile = shader => {
    shader.fragmentShader = shader.fragmentShader.replace("#include <color_fragment>", `#include <color_fragment>
      float away = length(gl_PointCoord - 0.5) * 2.0;
      if (away > 1.0) discard;
      ${soft ? "diffuseColor.a *= (1.0 - away) * (1.0 - away);" : "diffuseColor.rgb *= 1.0 - 0.45 * away * away;"}`);
  };
  material.customProgramCacheKey = () => soft ? "thingy-point-glow" : "thingy-point";
  return material;
}

/// What one drawable becomes in its layer's style: itself, and its glow when it has one.
function styled(object, style, materials) {
  const once = (kind, make) => {
    const key = `${kind} ${object.material.uuid}`;
    if (!materials.has(key)) materials.set(key, make());
    return materials.get(key);
  };
  const own = object.material;
  const color = style.color ? new Color(style.color) : own.color.clone();
  const vertexColors = own.vertexColors && !style.color;
  const opacity = within(style.opacity, 0.02, 1, own.opacity);
  const glow = within(style.glow, 0, 1, 0);
  const look = { color, vertexColors, opacity, transparent: opacity < 1 || own.transparent, depthWrite: opacity >= 1 };
  const light = { color, vertexColors, transparent: true, depthWrite: false, blending: AdditiveBlending };

  if (object.isMesh) {
    const material = once("mesh", () => {
      const copy = own.clone();
      copy.color?.copy(color);
      copy.vertexColors = vertexColors;
      if (style.color) copy.map = null;
      copy.opacity = opacity;
      copy.transparent = look.transparent;
      // A see-through surface must not hide what is inside it.
      if (opacity < 1) copy.depthWrite = false;

      if (glow > 0 && copy.emissive) {
        copy.emissive.copy(color);
        copy.emissiveIntensity = glow;
        copy.emissiveMap = copy.map;
      }
      return copy;
    });
    object.material = material;
    return [object];
  }

  if (object.isPoints) {
    const size = within(style.size, 0.5, 40, POINT_SIZE);
    const points = new Points(object.geometry, once("points", () => pointMaterial({ ...look, size }, false)));
    if (!glow) return [points];
    return [points, new Points(object.geometry, once("point glow", () => pointMaterial({ ...light, size: size * 2.6 + 4, opacity: glow * opacity * 0.7 }, true)))];
  }

  const thickness = within(style.thickness, 0.5, 20, 1);

  if (thickness <= 1 && !glow) {
    const lines = object.clone(false);
    lines.material = once("line", () => new LineBasicMaterial(look));
    return [lines];
  }

  const pairs = segments(object);
  const lines = wideLines(pairs, once("wide line", () => new LineMaterial({ ...look, linewidth: thickness })));
  if (!glow) return [lines];
  return [lines, ...[[2, 3, 0.3], [4, 8, 0.12]].map(([times, plus, share], ring) =>
    wideLines(pairs, once(`line glow ${ring}`, () => new LineMaterial({ ...light, linewidth: thickness * times + plus, opacity: glow * opacity * share }))))];
}

/// The clip of `name`, bound to the parts of this copy: names repeat between copies.
function boundClip(clips, name, copyOf) {
  const clip = clips.find(each => each.name === name)?.clone();
  if (!clip) return null;

  clip.tracks = clip.tracks.flatMap(track => {
    const dot = track.name.lastIndexOf(".");
    const part = copyOf.get(track.name.slice(0, dot));
    if (!part) return [];
    track.name = `${part.uuid}${track.name.slice(dot)}`;
    return [track];
  });
  return clip.tracks.length ? clip : null;
}

/// A copy of a read model, styled and scaled as `spec` asks and centered on its own origin.
/// `parts` are what it draws, without glows, with how many lines or points each has.
export function place({ root, clips }, spec) {
  const copy = clone(root);
  const copyOf = new Map();
  (function pair(from, to) {
    copyOf.set(from.uuid, to);
    if (from.name) copyOf.set(from.name, to);
    from.children.forEach((child, at) => pair(child, to.children[at]));
  })(root, copy);

  // Its animation's first moment and hidden layers must not change how large it is.
  copy.updateMatrixWorld(true);
  const bounds = new Box3().setFromObject(copy);
  const longest = Math.max(...bounds.getSize(new Vector3()).toArray());

  const layers = spec.layers && typeof spec.layers === "object" ? spec.layers : {};
  const nameOf = node => node.userData.name ?? node.name;
  const ownStyle = node => {
    const name = nameOf(node);
    return name && Object.hasOwn(layers, name) && layers[name] && typeof layers[name] === "object" ? layers[name] : {};
  };
  // An inner layer changes only what it names of the layers around it.
  const styleOf = node => ({ ...(node.parent ? styleOf(node.parent) : {}), ...ownStyle(node) });
  const moved = (from, to) => {
    swap(from, to);
    for (const label of labels) if (label.node === from) label.node = to;
    for (const [name, part] of copyOf) if (part === from) copyOf.set(name, to);
  };
  const drawables = [], labels = [], parts = [];
  const materials = new Map();

  copy.traverse(node => {
    if (node.isMesh || node.isLine || node.isPoints) drawables.push(node);
    const { label: text } = ownStyle(node);
    if (typeof text === "string" && text.trim() && styleOf(node).visible !== false) labels.push({ node, text });
  });

  for (const object of drawables) {
    const style = styleOf(object);

    if (style.visible === false) {
      // The parts under it may belong to a layer that shows.
      moved(object, new Group());
      continue;
    }

    const look = JSON.stringify(style);
    if (!materials.has(look)) materials.set(look, new Map());
    const [drawn, ...glows] = styled(object, style, materials.get(look));
    if (drawn !== object) moved(object, drawn);

    for (const each of glows) {
      each.userData.glow = true;
      each.renderOrder = 1;
      drawn.add(each);
    }
    drawn.userData.lines = object.isLine ? segmentCount(object) : 0;
    drawn.userData.points = object.isPoints ? object.geometry.attributes.position.count : 0;
    parts.push(drawn);
  }

  const inner = new Group();
  const center = bounds.isEmpty() ? new Vector3() : bounds.getCenter(new Vector3());
  const scale = longest > 0 && Number.isFinite(longest) ? within(spec.fit, 0.01, 1000, 4) / longest : 1;
  copy.position.sub(center);
  inner.scale.setScalar(scale);
  inner.add(copy);

  return { object: inner, clip: typeof spec.clip === "string" ? boundClip(clips, spec.clip, copyOf) : null, labels, parts };
}

function swap(from, to) {
  if (from === to) return;
  to.name = from.name;
  to.userData = { ...from.userData };
  to.position.copy(from.position);
  to.quaternion.copy(from.quaternion);
  to.scale.copy(from.scale);
  const { parent } = from;
  to.add(...from.children);
  parent.children[parent.children.indexOf(from)] = to;
  to.parent = parent;
  from.parent = null;
}

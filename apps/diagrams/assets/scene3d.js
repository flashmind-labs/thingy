// Sandboxed interactive 3D scene viewer for declarative JSON ```3d blocks.
(() => {
  const $ = id => document.getElementById(id);
  const stage = $("stage"), labelsLayer = $("labels"), code = $("code"), status = $("status"), footer = $("footer");
  const menu = $("menu");

  const palettes = {
    dark: { bg: "#151617", fg: "#e3e4e6", muted: "#8a8f98", box: "#1c1d1f", line: "#34363c", accent: "#5e6ad2" },
    light: { bg: "#ffffff", fg: "#242b37", muted: "#6b6f74", box: "#f0f0ee", line: "#d0d0cc", accent: "#5e6ad2" },
  };
  let colors = palettes.dark;
  let source = "", expanded = false, busy = false, queued = null, engine = null;
  /// The model files the newest source names, and those that came: `{ parsed }` or `{ error }`.
  let wanted = new Set();
  const files = new Map();
  let lastInput = null;
  let active = null; // { renderer, scene, camera, controls, reset, setWireframe, setPlaying, snapshot, dispose, resize, animated, playing, wireframe }

  const MAX_SOURCE = 50000;
  const MAX_OBJECTS = 256;
  const MAX_DEPTH = 8;
  const MAX_POINTS = 512;
  const DEG = Math.PI / 180;

  function paletteFor(input) {
    const base = input.dark === false ? palettes.light : palettes.dark;
    const given = input.palette && typeof input.palette === "object" ? input.palette : {};
    return Object.fromEntries(Object.entries(base).map(([key, value]) =>
      [key, typeof given[key] === "string" && /^#[0-9a-f]{6}$/i.test(given[key]) ? given[key] : value]));
  }

  function loadEngine() {
    return engine ??= new Promise((resolve, reject) => {
      if (globalThis.ThingyThree) { resolve(); return; }
      const script = document.createElement("script");
      script.src = "scene3d.min.js";
      script.onload = () => globalThis.ThingyThree ? resolve() : reject(new Error("3D engine unavailable."));
      script.onerror = () => reject(new Error("3D engine unavailable."));
      document.head.append(script);
    });
  }

  function send(action, extra = {}) {
    const message = { kind: "thingy-diagram", action, ...extra };
    if (window.webkit?.messageHandlers?.diagram) window.webkit.messageHandlers.diagram.postMessage(message);
    else if (window.thingyDiagram?.postMessage) window.thingyDiagram.postMessage(JSON.stringify(message));
    else if (parent !== window) parent.postMessage(message, "*");
  }

  const reportHeight = () => send("resize", { height: Math.ceil(document.querySelector("main").getBoundingClientRect().height) });
  new ResizeObserver(() => {
    active?.resize();
    reportHeight();
  }).observe(document.querySelector("main"));

  const num = (v, fallback) => typeof v === "number" && Number.isFinite(v) ? v : fallback;
  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
  function vec3(v, fallback = [0, 0, 0]) {
    if (typeof v === "number" && Number.isFinite(v)) return [v, v, v];
    if (!Array.isArray(v)) return fallback;
    return [num(v[0], fallback[0]), num(v[1], fallback[1]), num(v[2], fallback[2])];
  }
  function safeColor(T, value, fallback) {
    if (typeof value === "string" && value.trim()) {
      try { return new T.Color(value.trim()); } catch {}
    }
    if (typeof value === "number" && Number.isFinite(value)) return new T.Color(value);
    return new T.Color(fallback);
  }

  /// The ids of the files a block's models show, those in groups included.
  function modelFiles(objects, found = new Set(), depth = 0) {
    if (!Array.isArray(objects) || depth > MAX_DEPTH) return found;

    for (const spec of objects) {
      if (isModel(spec) && typeof spec.file === "string") found.add(spec.file);
      modelFiles(spec?.children, found, depth + 1);
    }
    return found;
  }
  const isModel = spec => typeof spec?.type === "string" && spec.type.trim().toLowerCase() === "model";

  function filesOf(text) {
    try { return modelFiles(JSON.parse(text)?.objects); } catch { return new Set(); }
  }

  function addLabel(state, obj, text, offset = null) {
    const el = document.createElement("span");
    el.className = "label";
    el.textContent = text.trim().slice(0, 60);
    labelsLayer.append(el);
    state.labels.push({ obj, el, text: el.textContent, offset, anchorOffset: null, fade: null, alpha: 1 });
  }

  function makeMaterial(T, spec, fallbackColor, doubleSide = false) {
    const opacity = clamp(num(spec.opacity, 1), 0.05, 1);
    const mat = new T.MeshStandardMaterial({
      color: safeColor(T, spec.color, fallbackColor),
      roughness: clamp(num(spec.roughness, 0.52), 0, 1),
      metalness: clamp(num(spec.metalness, 0.12), 0, 1),
      transparent: opacity < 1,
      opacity,
      wireframe: spec.wireframe === true,
      side: doubleSide ? T.DoubleSide : T.FrontSide,
    });
    if (spec.emissive != null) {
      mat.emissive = safeColor(T, spec.emissive, "#000000");
      mat.emissiveIntensity = clamp(num(spec.emissiveIntensity, 0.6), 0, 4);
    }
    return mat;
  }

  function buildArrow(T, spec, fallbackColor) {
    const from = new T.Vector3(...vec3(spec.from, [0, 0, 0]));
    let to;
    if (Array.isArray(spec.to)) {
      to = new T.Vector3(...vec3(spec.to, [0, 1, 0]));
    } else {
      const dir = new T.Vector3(...vec3(spec.dir, [0, 1, 0]));
      if (dir.lengthSq() === 0) dir.set(0, 1, 0);
      dir.normalize();
      to = from.clone().addScaledVector(dir, clamp(num(spec.length, 1.5), 0.05, 1000));
    }
    const delta = to.clone().sub(from);
    const total = delta.length();
    if (total < 1e-4) return null;

    const group = new T.Group();
    const headLen = clamp(num(spec.headLength, Math.min(total * 0.28, 0.35)), 0.02, total * 0.8);
    const shaftLen = Math.max(0.01, total - headLen);
    const shaftRadius = clamp(num(spec.radius, Math.max(0.025, total * 0.025)), 0.005, 5);
    const headRadius = clamp(num(spec.headRadius ?? spec.headWidth, shaftRadius * 2.6), shaftRadius * 1.3, 10);
    const mat = makeMaterial(T, spec, fallbackColor);

    const shaft = new T.Mesh(new T.CylinderGeometry(shaftRadius, shaftRadius, shaftLen, 16), mat);
    shaft.position.y = shaftLen / 2;
    const head = new T.Mesh(new T.ConeGeometry(headRadius, headLen, 20), mat);
    head.position.y = shaftLen + headLen / 2;
    group.add(shaft, head);

    group.position.copy(from);
    const quat = new T.Quaternion().setFromUnitVectors(new T.Vector3(0, 1, 0), delta.normalize());
    group.quaternion.copy(quat);
    return group;
  }

  function buildPoints(T, raw) {
    if (!Array.isArray(raw)) return [];
    const pts = [];
    for (const entry of raw.slice(0, MAX_POINTS)) {
      if (Array.isArray(entry) && entry.length >= 2) {
        pts.push(new T.Vector3(num(entry[0], 0), num(entry[1], 0), num(entry[2], 0)));
      }
    }
    return pts;
  }

  const KEY_EASES = new Set(["smooth", "linear", "step"]);
  const EASE_STEPS = 12;

  /// The keyframes of an object in time order, those without a usable time dropped.
  function keyframes(raw) {
    if (!Array.isArray(raw)) return [];
    return raw
      .filter(key => key && typeof key === "object" && num(key.t, -1) >= 0)
      .sort((a, b) => a.t - b.t);
  }

  /// One property's times and values. Easing is baked into extra linear
  /// samples: a spline through the keys would overshoot them.
  function bakeKeys(keys, read) {
    const times = [], values = [];
    const push = (t, value) => {
      if (times.length && t <= times[times.length - 1]) {
        values.splice(-value.length, value.length, ...value);
        return;
      }
      times.push(t);
      values.push(...value);
    };

    keys.forEach((key, i) => {
      const value = read(key);
      const previous = i ? keys[i - 1] : null;

      if (previous && key.t > previous.t) {
        const from = read(previous), span = key.t - previous.t;
        const ease = KEY_EASES.has(key.ease) ? key.ease : "smooth";
        if (ease === "step") push(key.t - Math.min(0.001, span / 2), from);
        if (ease === "smooth") {
          for (let step = 1; step < EASE_STEPS; step++) {
            const x = step / EASE_STEPS, eased = x * x * (3 - 2 * x);
            push(previous.t + span * x, from.map((v, axis) => v + (value[axis] - v) * eased));
          }
        }
      }

      push(key.t, value);
    });
    return { times, values };
  }

  /// Euler angles are keyed axis by axis, so a turn past 180 degrees keeps
  /// its direction, which a quaternion track would not.
  function rotationTracks(T, obj, times, values) {
    return ["x", "y", "z"].map((axis, at) =>
      new T.NumberKeyframeTrack(`${obj.uuid}.rotation[${axis}]`, times, values.filter((_, i) => i % 3 === at)));
  }

  /// Fades an object: a shape's own opacity, or a group's times each part's.
  function fadeTracks(T, obj, state, times, values) {
    const tracks = [], materials = new Set();
    obj.traverse(part => {
      const material = part.material;
      if (!material || materials.has(material) || state.fades.has(material)) return;
      materials.add(material);
      const base = obj.isGroup ? material.opacity : 1;
      material.transparent = true;
      state.fades.set(material, Math.max(...values) * base || 1);
      tracks.push(new T.NumberKeyframeTrack(`${part.uuid}.material.opacity`, times, values.map(v => v * base)));
    });
    return tracks;
  }

  /// The tracks of an object's `keys`, all on the scene's one clock.
  function keyTracks(T, spec, obj, state) {
    const keys = keyframes(spec.keys);
    const having = name => keys.filter(key => key[name] != null);
    const tracks = [];

    const positions = having("position");
    if (positions.length) {
      const { times, values } = bakeKeys(positions, key => vec3(key.position));
      tracks.push(new T.VectorKeyframeTrack(`${obj.uuid}.position`, times, values));
    }

    // An arrow's direction comes from its ends.
    const rotations = spec.type === "arrow" ? [] : having("rotation");
    if (rotations.length) {
      const { times, values } = bakeKeys(rotations, key => vec3(key.rotation).map(v => v * DEG));
      tracks.push(...rotationTracks(T, obj, times, values));
    }

    const scales = having("scale");
    if (scales.length) {
      const { times, values } = bakeKeys(scales, key => vec3(key.scale, [1, 1, 1]).map(v => clamp(v, -100, 100) || 1e-4));
      tracks.push(new T.VectorKeyframeTrack(`${obj.uuid}.scale`, times, values));
    }

    const opacities = having("opacity");
    if (opacities.length) {
      const { times, values } = bakeKeys(opacities, key => [clamp(num(key.opacity, 1), 0, 1)]);
      tracks.push(...fadeTracks(T, obj, state, times, values));
    }

    const tints = having("color");
    if (tints.length) {
      const { times, values } = bakeKeys(tints, key => safeColor(T, key.color, colors.accent).toArray());
      obj.traverse(part => {
        if (part.material) tracks.push(new T.ColorKeyframeTrack(`${part.uuid}.material.color`, times, values));
      });
    }

    state.lastKey = Math.max(state.lastKey, keys.at(-1)?.t ?? 0);
    return tracks;
  }

  /// Movement along a smooth curve at an even speed, on its own clock.
  function pathClip(T, path, obj) {
    const pts = buildPoints(T, path?.points);
    if (pts.length < 2) return null;
    const curve = new T.CatmullRomCurve3(pts, path.closed === true);
    const duration = Math.max(0.05, num(path.duration, 4));
    const samples = Math.max(32, pts.length * 12);
    curve.arcLengthDivisions = samples * 4;
    const times = [], places = [], turns = [];
    let yaw = 0;

    for (let i = 0; i <= samples; i++) {
      const u = i / samples;
      times.push(u * duration);
      places.push(...curve.getPointAt(u).toArray());

      const along = curve.getTangentAt(u);
      const level = Math.hypot(along.x, along.z);
      // A vertical stretch has no heading, so the last one holds.
      if (level > 1e-4) {
        const heading = Math.atan2(-along.z, along.x);
        yaw = i ? yaw + Math.atan2(Math.sin(heading - yaw), Math.cos(heading - yaw)) : heading;
      }
      turns.push(0, yaw, Math.atan2(along.y, level));
    }

    const tracks = [new T.VectorKeyframeTrack(`${obj.uuid}.position`, times, places)];
    if (path.align === true) tracks.push(...rotationTracks(T, obj, times, turns));
    return new T.AnimationClip("path", duration, tracks);
  }

  function buildObject(T, spec, state, depth) {
    if (!spec || typeof spec !== "object" || depth > MAX_DEPTH || state.count >= MAX_OBJECTS) return null;
    state.count++;

    const type = typeof spec.type === "string" ? spec.type.trim().toLowerCase() : "box";
    let obj = null;

    if (type === "group") {
      obj = new T.Group();
      if (Array.isArray(spec.children)) {
        for (const child of spec.children) {
          const built = buildObject(T, child, state, depth + 1);
          if (built) obj.add(built);
        }
      }
    } else if (type === "model") {
      obj = new T.Group();
      const parsed = files.get(spec.file)?.parsed;

      if (parsed) {
        const placed = T.models.place(parsed, spec);
        obj.add(placed.object);
        state.parts.push(...placed.parts);
        for (const { node, text } of placed.labels) addLabel(state, node, text);
        if (placed.clip) state.clips.push({ clip: placed.clip, loop: true });
      }
    } else if (type === "arrow") {
      obj = buildArrow(T, spec, colors.accent);
    } else if (type === "line") {
      const pts = buildPoints(T, spec.points);
      if (pts.length < 2) return null;
      const geo = new T.BufferGeometry().setFromPoints(pts);
      const mat = new T.LineBasicMaterial({ color: safeColor(T, spec.color, colors.accent) });
      obj = new T.Line(geo, mat);
    } else if (type === "tube") {
      const pts = buildPoints(T, spec.points);
      if (pts.length < 2) return null;
      const curve = new T.CatmullRomCurve3(pts, spec.closed === true);
      const segments = clamp(Math.round(num(spec.segments, pts.length * 12)), 8, 256);
      const radius = clamp(num(spec.radius, 0.04), 0.005, 10);
      const geo = new T.TubeGeometry(curve, segments, radius, 14, spec.closed === true);
      obj = new T.Mesh(geo, makeMaterial(T, spec, colors.accent));
    } else {
      let geo = null;
      let doubleSide = false;
      if (type === "box" || type === "cube") {
        const [w, h, d] = vec3(spec.size, [1, 1, 1]).map(v => clamp(Math.abs(v), 0.01, 500));
        geo = new T.BoxGeometry(w, h, d);
      } else if (type === "sphere") {
        const r = clamp(Math.abs(num(spec.radius, 0.5)), 0.01, 500);
        geo = new T.SphereGeometry(r, 32, 24);
      } else if (type === "cylinder") {
        const r = clamp(Math.abs(num(spec.radius, 0.5)), 0.005, 500);
        const rt = clamp(Math.abs(num(spec.radiusTop, r)), 0, 500);
        const rb = clamp(Math.abs(num(spec.radiusBottom, r)), 0, 500);
        const h = clamp(Math.abs(num(spec.height, 1)), 0.01, 500);
        const seg = clamp(Math.round(num(spec.segments, 32)), 3, 64);
        geo = new T.CylinderGeometry(rt, rb, h, seg, 1, spec.openEnded === true);
        doubleSide = spec.openEnded === true;
      } else if (type === "cone") {
        const r = clamp(Math.abs(num(spec.radius, 0.5)), 0.01, 500);
        const h = clamp(Math.abs(num(spec.height, 1)), 0.01, 500);
        const seg = clamp(Math.round(num(spec.segments, 32)), 3, 64);
        geo = new T.ConeGeometry(r, h, seg);
      } else if (type === "torus") {
        const r = clamp(Math.abs(num(spec.radius, 0.6)), 0.01, 500);
        const tube = clamp(Math.abs(num(spec.tube, 0.16)), 0.005, 250);
        geo = new T.TorusGeometry(r, tube, 20, 48);
      } else if (type === "capsule") {
        const r = clamp(Math.abs(num(spec.radius, 0.35)), 0.01, 500);
        const len = clamp(Math.abs(num(spec.length ?? spec.height, 0.8)), 0.01, 500);
        geo = new T.CapsuleGeometry(r, len, 12, 24);
      } else if (type === "plane") {
        const [w, h] = vec3(spec.size, [2, 2, 1]).map(v => clamp(Math.abs(v), 0.01, 500));
        geo = new T.PlaneGeometry(w, h);
        doubleSide = true;
      } else if (type === "ring") {
        const outer = clamp(Math.abs(num(spec.outerRadius ?? spec.radius, 0.8)), 0.02, 500);
        const inner = clamp(Math.abs(num(spec.innerRadius, outer * 0.5)), 0.005, outer - 0.001);
        geo = new T.RingGeometry(inner, outer, 36);
        doubleSide = true;
      } else if (type === "icosahedron") {
        geo = new T.IcosahedronGeometry(clamp(Math.abs(num(spec.radius, 0.6)), 0.01, 500), clamp(Math.round(num(spec.detail, 0)), 0, 3));
      } else if (type === "octahedron") {
        geo = new T.OctahedronGeometry(clamp(Math.abs(num(spec.radius, 0.6)), 0.01, 500), clamp(Math.round(num(spec.detail, 0)), 0, 3));
      } else if (type === "dodecahedron") {
        geo = new T.DodecahedronGeometry(clamp(Math.abs(num(spec.radius, 0.6)), 0.01, 500), clamp(Math.round(num(spec.detail, 0)), 0, 3));
      } else {
        return null;
      }
      obj = new T.Mesh(geo, makeMaterial(T, spec, colors.accent, doubleSide));
    }

    if (!obj) return null;

    if (type !== "arrow") {
      if (spec.position) obj.position.set(...vec3(spec.position));
      if (spec.rotation) {
        const [rx, ry, rz] = vec3(spec.rotation);
        obj.rotation.set(rx * DEG, ry * DEG, rz * DEG);
      }
    }
    if (spec.scale != null) {
      const [sx, sy, sz] = vec3(spec.scale, [1, 1, 1]).map(v => clamp(v, -100, 100) || 1);
      obj.scale.set(sx, sy, sz);
    }

    if (typeof spec.label === "string" && spec.label.trim()) {
      addLabel(state, obj, spec.label, spec.labelOffset ? new T.Vector3(...vec3(spec.labelOffset)) : null);
    }

    const path = spec.path ? pathClip(T, spec.path, obj) : null;
    if (path) state.clips.push({ clip: path, loop: spec.path.loop !== false });
    const driven = new Set(path?.tracks.map(track => track.name));
    const keyed = keyTracks(T, spec, obj, state).filter(track => !driven.has(track.name));
    state.tracks.push(...keyed);
    for (const track of keyed) driven.add(track.name);

    // Keys and paths set a place or a turn outright, so they win over the
    // steady motions of the same property.
    if (Array.isArray(spec.spin) && !driven.has(`${obj.uuid}.rotation[x]`)) {
      const [vx, vy, vz] = vec3(spec.spin);
      if (vx || vy || vz) state.anims.push({ kind: "spin", obj, vx: vx * DEG, vy: vy * DEG, vz: vz * DEG });
    }
    if (spec.bob && typeof spec.bob === "object" && !driven.has(`${obj.uuid}.position`)) {
      const axis = ["x", "y", "z"].includes(spec.bob.axis) ? spec.bob.axis : "y";
      const amplitude = clamp(num(spec.bob.amplitude, 0.12), 0, 20);
      const speed = clamp(num(spec.bob.speed, 1.5), 0.05, 20);
      if (amplitude > 0) state.anims.push({ kind: "bob", obj, axis, base: obj.position[axis], amplitude, speed });
    }

    return obj;
  }

  /// Plays the scene's keys and paths; null when it has none.
  function mountTimeline(T, spec, root, state) {
    if (state.tracks.length) {
      const duration = num(spec.duration, 0) > 0 ? spec.duration : state.lastKey || 1;
      state.clips.push({ clip: new T.AnimationClip("keys", duration, state.tracks), loop: spec.loop !== false });
    }
    if (!state.clips.length) return null;

    const mixer = new T.AnimationMixer(root);
    const actions = state.clips.map(({ clip, loop }) => {
      const action = mixer.clipAction(clip);
      action.setLoop(loop ? T.LoopRepeat : T.LoopOnce, Infinity);
      action.clampWhenFinished = true;
      return action.play();
    });

    const show = () => {
      // An invisible part must not hide what is behind it.
      for (const material of state.fades.keys()) material.visible = material.opacity > 0.002;
    };
    const advance = dt => { mixer.update(dt); show(); };
    const restart = () => {
      for (const action of actions) action.reset().play();
      advance(0);
    };
    const poseAt = share => {
      for (const action of actions) action.time = action.getClip().duration * share;
      advance(0);
    };

    return {
      advance, restart, poseAt,
      endless: state.clips.some(({ loop }) => loop),
      finished: () => actions.every(action => action.paused),
      dispose() { mixer.stopAllAction(); mixer.uncacheRoot(root); },
    };
  }

  function mountScene(spec, dark) {
    const T = globalThis.ThingyThree;
    const rawObjects = Array.isArray(spec) ? spec : (Array.isArray(spec?.objects) ? spec.objects : null);
    if (!rawObjects || !rawObjects.length) throw new Error("3D scene must include at least one object.");

    const renderer = new T.WebGLRenderer({ antialias: devicePixelRatio < 2, alpha: false, preserveDrawingBuffer: false });
    renderer.setPixelRatio(Math.min(2, devicePixelRatio));
    renderer.outputColorSpace = T.SRGBColorSpace;
    const bgHex = typeof spec.background === "string" && spec.background !== "auto" ? spec.background : colors.bg;
    const bgColor = safeColor(T, bgHex, colors.bg);
    renderer.setClearColor(bgColor, 1);
    // Rolls bright highlights off and leaves the colors a scene asks for.
    renderer.toneMapping = T.NeutralToneMapping;
    renderer.shadowMap.enabled = true;
    renderer.shadowMap.type = T.PCFShadowMap;
    renderer.shadowMap.autoUpdate = false;

    const scene = new T.Scene();
    // A lit room for surfaces to reflect, made here since nothing is fetched.
    const pmrem = new T.PMREMGenerator(renderer);
    const room = new T.RoomEnvironment();
    const environment = pmrem.fromScene(room, 0.04);
    room.dispose();
    pmrem.dispose();
    scene.environment = environment.texture;
    scene.environmentIntensity = dark ? 0.4 : 0.45;
    scene.add(new T.HemisphereLight(dark ? 0xe6eef6 : 0xffffff, dark ? 0x1b2028 : 0xb8bcc4, 0.3));
    const key = new T.DirectionalLight(0xffffff, 1.8);
    const fill = new T.DirectionalLight(0x9dc3f0, 0.5);
    scene.add(key, key.target, fill);

    const root = new T.Group();
    const state = { count: 0, labels: [], parts: [], anims: [], tracks: [], clips: [], fades: new Map(), lastKey: 0 };
    labelsLayer.textContent = "";
    for (const item of rawObjects) {
      const built = buildObject(T, item, state, 0);
      if (built) root.add(built);
    }
    if (!root.children.length) throw new Error("3D scene has no valid objects.");
    scene.add(root);

    scene.updateMatrixWorld(true);
    const bounds = new T.Box3().setFromObject(root);
    // Nothing to measure while its models are on their way.
    if (bounds.isEmpty()) bounds.set(new T.Vector3(-1, -1, -1), new T.Vector3(1, 1, 1));
    const restRadius = Math.max(bounds.getSize(new T.Vector3()).length() / 2, 0.5);

    const objBox = new T.Box3();
    const objSize = new T.Vector3();
    const objCenter = new T.Vector3();
    const objOrigin = new T.Vector3();
    for (const item of state.labels) {
      if (item.offset) continue;
      objBox.setFromObject(item.obj);
      if (objBox.isEmpty()) continue;
      objBox.getSize(objSize);
      objBox.getCenter(objCenter);
      item.obj.getWorldPosition(objOrigin);
      const lift = Math.min(Math.max(objSize.y * 0.18, restRadius * 0.03), restRadius * 0.1);
      item.anchorOffset = new T.Vector3(
        objCenter.x - objOrigin.x,
        objBox.max.y - objOrigin.y + lift,
        objCenter.z - objOrigin.z,
      );
    }

    const cornersOf = box => [box.min.x, box.max.x].flatMap(x =>
      [box.min.y, box.max.y].flatMap(y =>
        [box.min.z, box.max.z].map(z => new T.Vector3(x, y, z))));
    // Frames everywhere the parts move to, not only where they start. The
    // box around it all is mostly empty, so each part's own box counts.
    let framed = [];
    const timeline = mountTimeline(T, spec, root, state);
    if (timeline) {
      bounds.makeEmpty();
      for (let i = 0; i <= 32; i++) {
        timeline.poseAt(i / 32);
        root.updateMatrixWorld(true);
        root.traverse(part => {
          if (!part.geometry || part.userData.glow) return;
          // A rigged part is where its bones put it, which its own points do not say.
          if (part.isSkinnedMesh) part.computeBoundingBox();
          else if (!part.geometry.boundingBox) part.geometry.computeBoundingBox();
          objBox.copy(part.isSkinnedMesh ? part.boundingBox : part.geometry.boundingBox).applyMatrix4(part.matrixWorld);
          bounds.union(objBox);
          framed.push(...cornersOf(objBox));
        });
      }
      timeline.restart();
      if (bounds.isEmpty()) bounds.set(new T.Vector3(-1, -1, -1), new T.Vector3(1, 1, 1));
    } else {
      framed = cornersOf(bounds);
    }
    const size = bounds.getSize(new T.Vector3());
    const center = bounds.getCenter(new T.Vector3());
    const radius = Math.max(size.length() / 2, 0.5);

    let ground = null;
    if (spec.grid !== false) {
      const gridSize = Math.max(4, Math.ceil(radius * 4));
      const grid = new T.GridHelper(
        gridSize,
        Math.min(40, Math.max(8, Math.round(gridSize * 2))),
        safeColor(T, colors.line, dark ? "#34363c" : "#d0d0cc"),
        safeColor(T, colors.box, dark ? "#222429" : "#e5e5e2"),
      );
      grid.material.toneMapped = false;
      grid.position.set(center.x, Number.isFinite(bounds.min.y) ? bounds.min.y - 0.002 : 0, center.z);
      scene.add(grid);

      // Shows nothing but the shadows that fall on it.
      ground = new T.Mesh(new T.PlaneGeometry(gridSize, gridSize), new T.ShadowMaterial({ opacity: dark ? 0.45 : 0.2 }));
      ground.rotation.x = -Math.PI / 2;
      ground.position.set(center.x, grid.position.y - 0.002, center.z);
      ground.receiveShadow = true;
      scene.add(ground);
    }
    if (spec.axes === true) {
      const axes = new T.AxesHelper(radius * 1.2);
      axes.material.toneMapped = false;
      scene.add(axes);
    }

    key.position.set(center.x + radius * 2.2, center.y + radius * 3.2, center.z + radius * 2.4);
    key.target.position.copy(center);
    key.castShadow = true;
    key.shadow.mapSize.set(2048, 2048);
    key.shadow.radius = 3;
    key.shadow.normalBias = radius * 0.004;
    const reach = radius * 1.3, away = key.position.distanceTo(center);
    Object.assign(key.shadow.camera, {
      left: -reach, right: reach, top: reach, bottom: -reach,
      near: Math.max(0.01, away - radius * 2), far: away + radius * 4,
    });
    fill.position.set(center.x - radius * 2.2, center.y + radius * 1.2, center.z - radius * 1.8);

    const fov = clamp(num(spec.camera?.fov, 40), 15, 90);
    const camera = new T.PerspectiveCamera(fov, 1, Math.max(0.01, radius / 100), Math.max(100, radius * 100));
    const controls = new T.OrbitControls(camera, renderer.domElement);
    controls.enableDamping = false;

    const defaultTarget = spec.camera?.target ? new T.Vector3(...vec3(spec.camera.target)) : center.clone();
    const viewDir = new T.Vector3(1, 0.72, 1.25).normalize();
    const viewForward = viewDir.clone().negate();
    const viewRight = new T.Vector3().crossVectors(viewForward, new T.Vector3(0, 1, 0)).normalize();
    const viewUp = new T.Vector3().crossVectors(viewRight, viewForward).normalize();
    const boxCorners = framed.map(corner => corner.sub(defaultTarget));

    const reset = () => {
      const w = stage.clientWidth, h = stage.clientHeight;
      if (w && h) {
        camera.aspect = w / h;
        camera.updateProjectionMatrix();
      }
      if (spec.camera?.position) {
        camera.position.set(...vec3(spec.camera.position));
      } else {
        const tanV = Math.tan((fov * DEG) / 2);
        const tanH = tanV * Math.max(camera.aspect, 0.5);
        let dist = radius * 1.2;
        for (const corner of boxCorners) {
          const rx = Math.abs(corner.dot(viewRight));
          const ry = Math.abs(corner.dot(viewUp));
          const rz = corner.dot(viewDir);
          dist = Math.max(dist, Math.max(ry / tanV, rx / tanH) * 1.28 + rz);
        }
        camera.position.copy(defaultTarget).addScaledVector(viewDir, dist);
      }
      controls.target.copy(defaultTarget);
      controls.update();
      request();
    };

    let meshes = 0, triangles = 0, lines = 0, points = 0;
    const flat = new Set();
    for (const part of state.parts) {
      lines += part.userData.lines;
      points += part.userData.points;
      if (!part.userData.lines && !part.userData.points) continue;
      meshes++;
      part.traverse(each => { if (each === part || each.userData.glow) flat.add(each); });
    }
    const materials = new Set();
    const solids = [];
    root.traverse(o => {
      // Lines and points neither cast nor catch a shadow, and have no wireframe.
      if (!(o instanceof T.Mesh) || flat.has(o)) return;
      o.receiveShadow = true;
      solids.push(o);
      meshes++;
      const g = o.geometry;
      triangles += Math.round((g.index ? g.index.count : g.attributes.position?.count ?? 0) / 3);
      if (Array.isArray(o.material)) o.material.forEach(m => materials.add(m));
      else if (o.material) materials.add(o.material);
    });

    const stageCanvas = renderer.domElement;
    stage.prepend(stageCanvas);

    const proj = new T.Vector3();
    const worldPos = new T.Vector3();
    const worldScale = new T.Vector3();
    let lastFontSize = 0;
    let lastMaxLabelW = 0;
    function updateLabels() {
      if (!state.labels.length) return;
      const w = stage.clientWidth, h = stage.clientHeight;
      if (!w || !h) return;

      const tanHalfFov = Math.tan((camera.fov * DEG) / 2);
      const minDim = Math.min(w, h);
      const maxLabelW = Math.round(clamp(w * 0.28, 96, 170));
      const viewportFont = clamp(minDim * 0.031, 8.5, 11);
      const visible = [];

      for (let idx = 0; idx < state.labels.length; idx++) {
        const item = state.labels[idx];
        item.obj.getWorldPosition(worldPos);
        if (item.offset) worldPos.add(item.offset);
        else if (item.anchorOffset) worldPos.add(item.anchorOffset);
        proj.copy(worldPos).project(camera);
        item.alpha = item.fade ? clamp(item.fade.opacity / state.fades.get(item.fade), 0, 1) : 1;
        item.el.style.opacity = String(item.alpha);
        const shown = item.alpha > 0.02 && item.obj.getWorldScale(worldScale).length() > 0.02;
        const inView = proj.z >= -1 && proj.z <= 1 && shown;
        item.el.hidden = !inView;
        if (!inView) {
          item.screen = { x: 0, y: 0, w: 0, h: 0, fontSize: 10, visible: false };
          continue;
        }
        visible.push({
          item,
          idx,
          ax: (proj.x * 0.5 + 0.5) * w,
          ay: (-proj.y * 0.5 + 0.5) * h,
          dist: Math.max(camera.position.distanceTo(worldPos), 0.001),
        });
      }

      if (!visible.length) return;

      const targetDist = Math.max(camera.position.distanceTo(controls.target), 0.001);
      const scenePx = (2 * radius) * h / (2 * targetDist * tanHalfFov);
      const zoomFactor = clamp((scenePx / minDim) / 1.15, 0.78, 1.02);
      const densityFactor = 1 - clamp((visible.length - 4) * 0.03, 0, 0.14);

      let crowdFactor = 1;
      if (visible.length >= 2) {
        const nearest = visible.map((a, i) => {
          let best = Infinity;
          for (let j = 0; j < visible.length; j++) {
            if (i === j) continue;
            const d = Math.hypot(a.ax - visible[j].ax, a.ay - visible[j].ay);
            if (d < best) best = d;
          }
          return best;
        }).sort((a, b) => a - b);
        const p25 = nearest[Math.floor((nearest.length - 1) * 0.25)];
        crowdFactor = clamp(p25 / 65, 0.85, 1);
      }

      const fitFactor = Math.min(densityFactor, crowdFactor);
      const fontSize = Math.round(clamp(viewportFont * zoomFactor * fitFactor, 8, 11) * 2) / 2;
      if (fontSize !== lastFontSize || maxLabelW !== lastMaxLabelW) {
        lastFontSize = fontSize;
        lastMaxLabelW = maxLabelW;
        for (const item of state.labels) {
          item.el.style.fontSize = `${fontSize}px`;
          item.el.style.maxWidth = `${maxLabelW}px`;
        }
      }

      for (const entry of visible) {
        entry.bw = entry.item.el.offsetWidth;
        entry.bh = entry.item.el.offsetHeight;
      }

      // Place nearest labels first so foreground tags stay closest to their objects.
      visible.sort((a, b) => (a.dist - b.dist) || (a.ay - b.ay) || (a.ax - b.ax) || (a.idx - b.idx));

      const edge = 4, gap = 2;
      const placed = [];
      const overlaps = (cx, cy, bw, bh) => {
        for (const p of placed) {
          if (Math.abs(cx - p.x) < (bw + p.w) / 2 + gap && Math.abs(cy - p.y) < (bh + p.h) / 2 + gap) return true;
        }
        return false;
      };
      const overlapArea = (cx, cy, bw, bh) => {
        let area = 0;
        for (const p of placed) {
          const ox = (bw + p.w) / 2 + gap - Math.abs(cx - p.x);
          const oy = (bh + p.h) / 2 + gap - Math.abs(cy - p.y);
          if (ox > 0 && oy > 0) area += ox * oy;
        }
        return area;
      };

      for (let i = 0; i < visible.length; i++) {
        const entry = visible[i];
        const minX = Math.min(w / 2, edge + entry.bw / 2);
        const maxX = Math.max(w / 2, w - edge - entry.bw / 2);
        const minY = Math.min(h / 2, edge + entry.bh / 2);
        const maxY = Math.max(h / 2, h - edge - entry.bh / 2);
        const baseX = clamp(entry.ax, minX, maxX);
        const baseY = clamp(entry.ay, minY, maxY);

        let bestX = baseX, bestY = baseY;
        if (overlaps(baseX, baseY, entry.bw, entry.bh)) {
          const stepY = Math.max(4, Math.round((entry.bh + gap) * 0.5));
          const stepX = Math.max(16, Math.round(entry.bw * 0.45));
          let bestScore = Infinity;
          let foundClear = false;
          const tryPoint = (rawX, rawY, penalty = 0) => {
            const cx = clamp(rawX, minX, maxX);
            const cy = clamp(rawY, minY, maxY);
            const distSq = (cx - baseX) ** 2 + (cy - baseY) ** 2 + penalty;
            if (!overlaps(cx, cy, entry.bw, entry.bh)) {
              if (!foundClear || distSq < bestScore) {
                foundClear = true;
                bestScore = distSq;
                bestX = cx;
                bestY = cy;
              }
            } else if (!foundClear) {
              const score = overlapArea(cx, cy, entry.bw, entry.bh) * 100 + distSq;
              if (score < bestScore) {
                bestScore = score;
                bestX = cx;
                bestY = cy;
              }
            }
          };

          // Prefer staying aligned vertically above or below the object before drifting sideways.
          for (let step = 1; step <= 8 && !foundClear; step++) {
            tryPoint(baseX, baseY - step * stepY);
            tryPoint(baseX, baseY + step * stepY);
          }
          for (let ring = 1; ring <= 4 && !foundClear; ring++) {
            const dx = stepX * ring;
            const dy = stepY * ring;
            tryPoint(baseX - dx, baseY - dy, 400);
            tryPoint(baseX + dx, baseY - dy, 400);
            tryPoint(baseX - dx, baseY + dy, 400);
            tryPoint(baseX + dx, baseY + dy, 400);
          }
        }

        placed.push({ x: bestX, y: bestY, w: entry.bw, h: entry.bh });
        entry.item.el.style.left = `${bestX}px`;
        entry.item.el.style.top = `${bestY}px`;
        entry.item.el.style.zIndex = String(visible.length - i);
        entry.item.screen = { x: bestX, y: bestY, w: entry.bw, h: entry.bh, fontSize, visible: true };
      }
    }

    // A label fades with what it names.
    for (const item of state.labels) {
      item.obj.traverse(part => { if (!item.fade && state.fades.has(part.material)) item.fade = part.material; });
    }

    let raf = 0, last = 0, elapsed = 0, disposed = false, unseen = false;
    const animated = state.anims.length > 0 || timeline !== null;
    let playing = animated && !matchMedia("(prefers-reduced-motion: reduce)").matches;
    // Without motion, a scene that builds itself up shows its finished state.
    let atEnd = !playing && timeline !== null;
    if (atEnd) timeline.poseAt(1);
    let wireframe = false;

    // Glass, and a part that has faded out, casts no shadow.
    const castShadows = () => {
      for (const part of solids) part.castShadow = part.material.opacity > 0.5 && !part.material.wireframe;
      renderer.shadowMap.needsUpdate = true;
    };
    castShadows();

    const draw = () => {
      if (disposed) return;
      renderer.render(scene, camera);
      updateLabels();
    };
    const frame = now => {
      raf = 0;
      if (disposed || document.hidden || unseen) { last = 0; return; }
      if (playing) {
        const dt = last ? Math.min(0.1, (now - last) / 1000) : 0;
        last = now;
        elapsed += dt;
        for (const anim of state.anims) {
          if (anim.kind === "spin") {
            anim.obj.rotation.x += anim.vx * dt;
            anim.obj.rotation.y += anim.vy * dt;
            anim.obj.rotation.z += anim.vz * dt;
          } else if (anim.kind === "bob") {
            anim.obj.position[anim.axis] = anim.base + Math.sin(elapsed * anim.speed) * anim.amplitude;
          }
        }
        timeline?.advance(dt);
        castShadows();
        if (timeline && !timeline.endless && !state.anims.length && timeline.finished()) {
          playing = false;
          atEnd = true;
          updatePlayButton();
        } else {
          raf = requestAnimationFrame(frame);
        }
      }
      draw();
    };
    const request = () => { if (!disposed && !raf) raf = requestAnimationFrame(frame); };
    // Out of sight in the chat, a scene costs nothing.
    const sight = new IntersectionObserver(entries => {
      unseen = !entries.at(-1).isIntersecting;
      last = 0;
      if (!unseen) request();
    });
    sight.observe(stage);
    const onVis = () => { if (!document.hidden) { last = 0; request(); } };
    document.addEventListener("visibilitychange", onVis);
    controls.addEventListener("change", request);

    const resize = () => {
      if (disposed) return;
      const w = stage.clientWidth, h = stage.clientHeight;
      if (!w || !h) return;
      renderer.setSize(w, h, false);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      draw();
    };

    const setWireframe = on => {
      wireframe = !!on;
      for (const m of materials) if ("wireframe" in m) m.wireframe = wireframe;
      castShadows();
      request();
    };

    const setPlaying = on => {
      playing = !!on && animated;
      last = 0;
      if (playing && atEnd) {
        atEnd = false;
        timeline.restart();
        castShadows();
      }
      if (playing) request();
    };

    const snapshot = () => {
      draw();
      const out = document.createElement("canvas");
      out.width = stageCanvas.width;
      out.height = stageCanvas.height;
      const ctx = out.getContext("2d");
      ctx.drawImage(stageCanvas, 0, 0);
      if (state.labels.length && stage.clientWidth > 0) {
        const scale = out.width / stage.clientWidth;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        for (const item of state.labels) {
          if (!item.screen?.visible) continue;
          ctx.globalAlpha = item.alpha;
          const fontSize = (item.screen.fontSize || 10) * scale;
          ctx.font = `500 ${Math.round(fontSize)}px system-ui, sans-serif`;
          const x = item.screen.x * scale, y = item.screen.y * scale;
          const padX = fontSize * 0.48;
          const boxH = item.screen.h ? item.screen.h * scale : fontSize * 1.6;
          const maxW = item.screen.w ? item.screen.w * scale : ctx.measureText(item.text).width + padX * 2;
          const textMax = Math.max(0, maxW - padX * 2);
          let labelText = item.text;
          if (ctx.measureText(labelText).width > textMax + 1) {
            while (labelText.length > 1 && ctx.measureText(`${labelText}…`).width > textMax) {
              labelText = labelText.slice(0, -1);
            }
            labelText = `${labelText}…`;
          }
          const boxW = Math.min(maxW, ctx.measureText(labelText).width + padX * 2);
          const rx = x - boxW / 2, ry = y - boxH / 2;
          const r = Math.min(fontSize * 0.36, boxH / 2);
          ctx.fillStyle = colors.box;
          ctx.strokeStyle = colors.line;
          ctx.lineWidth = Math.max(1, scale);
          ctx.beginPath();
          if (typeof ctx.roundRect === "function") ctx.roundRect(rx, ry, boxW, boxH, r);
          else ctx.rect(rx, ry, boxW, boxH);
          ctx.fill();
          ctx.stroke();
          ctx.fillStyle = colors.fg;
          ctx.fillText(labelText, x, y);
        }
      }
      return out.toDataURL("image/png").split(",")[1];
    };

    const dispose = () => {
      disposed = true;
      if (raf) cancelAnimationFrame(raf);
      sight.disconnect();
      document.removeEventListener("visibilitychange", onVis);
      controls.dispose();
      timeline?.dispose();
      root.traverse(o => {
        if (o.geometry) o.geometry.dispose();
        for (const material of [o.material].flat()) {
          if (!material) continue;
          for (const value of Object.values(material)) if (value?.isTexture) value.dispose();
          material.dispose();
        }
      });
      ground?.geometry.dispose();
      ground?.material.dispose();
      key.shadow.dispose();
      environment.dispose();
      renderer.dispose();
      stageCanvas.remove();
      labelsLayer.textContent = "";
    };

    resize();
    reset();
    if (playing) request();

    return {
      reset, resize, setWireframe, setPlaying, snapshot, dispose,
      animated,
      get playing() { return playing; },
      get wireframe() { return wireframe; },
      meta: [
        `${meshes} object${meshes === 1 ? "" : "s"}`,
        triangles || !(lines || points) ? `${triangles.toLocaleString()} triangles` : "",
        lines ? `${lines.toLocaleString()} line${lines === 1 ? "" : "s"}` : "",
        points ? `${points.toLocaleString()} point${points === 1 ? "" : "s"}` : "",
      ].filter(Boolean).join(" · "),
    };
  }

  function setControls(enabled) {
    for (const id of ["reset", "wireframe", "export", "copy-image", "png"]) $(id).disabled = !enabled;
  }

  function updatePlayButton() {
    if (!active?.animated) { $("play").hidden = true; return; }
    $("play").hidden = false;
    $("play").textContent = active.playing ? "Pause" : "Play";
    $("play").setAttribute("aria-pressed", String(active.playing));
  }

  function openMenu(x, y) {
    menu.hidden = false;
    menu.style.left = `${Math.max(4, Math.min(x, innerWidth - menu.offsetWidth - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(y, innerHeight - menu.offsetHeight - 4))}px`;
    menu.querySelector("button").focus();
  }
  function closeMenu() { menu.hidden = true; $("export").setAttribute("aria-expanded", "false"); }

  async function render(input) {
    if (typeof input.source !== "string") return;
    lastInput = input;
    wanted = filesOf(input.source);
    for (const id of files.keys()) if (!wanted.has(id)) files.delete(id);
    if (busy) { queued = input; return; }
    busy = true;
    closeMenu();
    setControls(false);
    if (active) { active.dispose(); active = null; }

    source = input.source;
    expanded = input.expanded === true;
    $("png").textContent = input.desktop ? "Save image to Downloads" : "Save image";
    document.body.classList.toggle("expanded", expanded);
    document.body.style.setProperty("--inset", `${expanded && Number.isFinite(input.inset) ? input.inset : 0}px`);
    $("expand").setAttribute("aria-label", expanded ? "Close" : "Expand");
    if (expanded) $("expand").textContent = "Close";
    code.textContent = source;
    if (input.dark != null) document.documentElement.style.colorScheme = input.dark ? "dark" : "light";
    colors = paletteFor(input);
    for (const [key, value] of Object.entries(colors)) document.documentElement.style.setProperty(`--${key}`, value);

    try {
      if (!source.trim() || source.length > MAX_SOURCE) throw new Error("3D scene is empty or too large.");
      const spec = JSON.parse(source);
      const title = typeof spec?.title === "string" && spec.title.trim() ? spec.title.trim().slice(0, 80) : "3D scene";
      $("kind").textContent = title;
      await loadEngine();
      stage.hidden = false;
      code.hidden = true;
      footer.hidden = false;
      status.textContent = fileStatus();
      active = mountScene(spec, input.dark !== false);
      $("meta").textContent = active.meta;
      $("source").disabled = false;
      $("source").setAttribute("aria-pressed", "false");
      $("wireframe").setAttribute("aria-pressed", "false");
      setControls(true);
      updatePlayButton();
      send("rendered", { source, format: "3d" });
    } catch {
      if (active) { active.dispose(); active = null; }
      $("kind").textContent = "3D scene";
      stage.hidden = true;
      footer.hidden = true;
      code.hidden = false;
      $("play").hidden = true;
      $("source").disabled = true;
      $("source").setAttribute("aria-pressed", "true");
      status.textContent = "Could not render 3D scene. Source is shown below.";
      send("error", { source, format: "3d" });
    } finally {
      busy = false;
      reportHeight();
      if (queued) { const next = queued; queued = null; void render(next); }
    }
  }

  /// Whether files are still to come, else why some could not be shown.
  function fileStatus() {
    if ([...wanted].some(id => !files.has(id))) return "Loading model...";
    return [...new Set([...files.values()].flatMap(({ error }) => error ?? []))].join(" ");
  }

  /// Takes a file the block names from the host, and draws again once it has them all.
  async function receive({ id, bytes, error }) {
    if (!wanted.has(id)) return;
    let file;

    try {
      if (!(bytes instanceof ArrayBuffer)) throw new Error(typeof error === "string" && error ? error : "Could not load this model.");
      await loadEngine();
      file = { parsed: await globalThis.ThingyThree.models.parse(bytes) };
    } catch (reason) {
      file = { error: reason.message };
    }

    if (!wanted.has(id)) return;
    files.set(id, file);
    if ([...wanted].every(each => files.has(each))) await render(lastInput);
  }

  window.renderScene3D = render;
  window.sceneFile = receive;
  addEventListener("message", event => {
    if (event.source !== parent || event.data?.kind !== "thingy-diagram") return;
    if (event.data.action === "render") render(event.data);
    else if (event.data.action === "file") receive(event.data);
  });

  $("reset").onclick = () => active?.reset();
  $("wireframe").onclick = () => {
    if (!active) return;
    const next = !active.wireframe;
    active.setWireframe(next);
    $("wireframe").setAttribute("aria-pressed", String(next));
  };
  $("play").onclick = () => {
    if (!active?.animated) return;
    active.setPlaying(!active.playing);
    updatePlayButton();
  };
  stage.addEventListener("dblclick", () => active?.reset());
  $("expand").onclick = () => send(expanded ? "close" : "expand");
  $("source").onclick = () => {
    const showCode = code.hidden;
    code.hidden = !showCode;
    stage.hidden = showCode;
    footer.hidden = showCode;
    $("source").setAttribute("aria-pressed", String(showCode));
    if (!showCode) active?.resize();
    reportHeight();
  };
  $("copy").onclick = () => send("copy", { text: source });
  $("export").onclick = () => {
    if (!menu.hidden) { closeMenu(); return; }
    const box = $("export").getBoundingClientRect();
    $("export").setAttribute("aria-expanded", "true");
    menu.hidden = false;
    openMenu(box.right - menu.offsetWidth, box.bottom + 4);
  };

  function imageAction(copy) {
    if (!active || busy) return;
    closeMenu();
    try {
      const data = active.snapshot();
      send(copy ? "copy-image" : "save", { name: "scene-3d.png", mime: "image/png", data });
    } catch {
      status.textContent = copy ? "Could not copy image." : "Could not export PNG.";
    }
  }

  menu.onclick = event => {
    const action = event.target.closest("[data-scene-action]")?.dataset.sceneAction;
    if (!action) return;
    closeMenu();
    if (action === "copy" || action === "save") imageAction(action === "copy");
    else $("copy").click();
  };
  addEventListener("pointerdown", event => { if (!menu.contains(event.target) && !$("export").contains(event.target)) closeMenu(); });
  addEventListener("blur", closeMenu);
  addEventListener("keydown", event => {
    if (!menu.hidden) {
      if (event.key === "Escape" || event.key === "Tab") { event.preventDefault(); closeMenu(); $("export").focus(); return; }
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const buttons = [...menu.querySelectorAll("button")];
        const at = buttons.indexOf(document.activeElement);
        buttons[(at + (event.key === "ArrowDown" ? 1 : buttons.length - 1)) % buttons.length].focus();
        return;
      }
    }
    if ((event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey && !event.isComposing
      && ["c", "s"].includes(event.key.toLowerCase()) && active && !stage.hidden && !getSelection()?.toString()) {
      event.preventDefault(); event.stopPropagation(); imageAction(event.key.toLowerCase() === "c");
    } else if (expanded && event.key === "Escape") {
      send("close");
    } else if (active && !stage.hidden && !event.metaKey && !event.ctrlKey && !event.altKey && event.key.toLowerCase() === "r") {
      active.reset();
    }
  });
  addEventListener("unload", () => active?.dispose());
  send("ready");
})();

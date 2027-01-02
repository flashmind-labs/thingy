// Only this local page receives diagram or SVG drawing text. Rendered SVG is displayed as an image.
(() => {
  const $ = id => document.getElementById(id);
  const stage = $("stage"), picture = $("picture"), code = $("code"), status = $("status");
  let source = "", format = "mermaid", svg = "", imageURL = "", expanded = false, zoom = 1, busy = false;
  let drag = null, queued = null, engine = null, png = "", pinch = 1;
  const touches = new Map();
  const menu = $("menu");
  // The chat sends its skin's colors; native clients without one get Thingy's default skin.
  const palettes = {
    dark: { bg: "#151617", fg: "#e3e4e6", muted: "#8a8f98", box: "#1c1d1f", line: "#34363c", accent: "#5e6ad2" },
    light: { bg: "#ffffff", fg: "#242b37", muted: "#6b6f74", box: "#f0f0ee", line: "#d0d0cc", accent: "#5e6ad2" },
  };
  // The hues a drawing names, such as `var(--red)`, for a skin that has fewer than four.
  const hues = {
    dark: { red: "#f07a6a", yellow: "#e9b949", green: "#6fcf97", blue: "#9dc3f0" },
    light: { red: "#c4473d", yellow: "#dc9a14", green: "#1f8a62", blue: "#2f76b5" },
  };
  let colors = palettes.dark;
  function paletteFor(input) {
    const base = input.dark === false ? palettes.light : palettes.dark;
    const given = input.palette && typeof input.palette === "object" ? input.palette : {};
    return Object.fromEntries(Object.entries(base).map(([key, value]) =>
      [key, typeof given[key] === "string" && /^#[0-9a-f]{6}$/i.test(given[key]) ? given[key] : value]));
  }
  function drawingColors(input) {
    const base = input.dark === false ? hues.light : hues.dark;
    const given = Object.entries(input.hues ?? {}).filter(([name, value]) => name in base && /^#[0-9a-f]{6}$/i.test(value));
    const own = new Set(given.map(([, value]) => value)).size === 4 ? Object.fromEntries(given) : base;
    // A light skin's yellow is dark enough to read as text, which is brown as a fill.
    if (input.dark === false) own.yellow = base.yellow;
    return { ...own, fg: colors.fg, muted: colors.muted, line: colors.line, panel: colors.box, bg: colors.bg };
  }
  /// Writes the colors a drawing names into it, so what is saved shows the same anywhere.
  function colorDrawing(text, named) {
    return text.replace(/var\(\s*--([a-z]+)\s*(?:,[^()]*)?\)/g, (whole, name) => Object.hasOwn(named, name) ? named[name] : whole);
  }
  function themeVariables(c, dark) {
    return { darkMode: dark, background: c.bg, fontFamily: "system-ui, sans-serif", fontSize: "14px",
      primaryColor: c.box, primaryTextColor: c.fg, primaryBorderColor: c.line, secondaryColor: c.box, secondaryTextColor: c.fg, secondaryBorderColor: c.line,
      tertiaryColor: c.bg, tertiaryTextColor: c.fg, tertiaryBorderColor: c.line, lineColor: c.muted, textColor: c.fg, titleColor: c.fg,
      mainBkg: c.box, nodeBorder: c.line, clusterBkg: c.bg, clusterBorder: c.line, edgeLabelBackground: c.bg,
      actorBkg: c.box, actorBorder: c.line, actorTextColor: c.fg, actorLineColor: c.line, signalColor: c.fg, signalTextColor: c.fg,
      labelBoxBkgColor: c.bg, labelBoxBorderColor: c.accent, labelTextColor: c.accent, loopTextColor: c.muted,
      noteBkgColor: c.box, noteTextColor: c.fg, noteBorderColor: c.line, activationBkgColor: c.box, activationBorderColor: c.line, sequenceNumberColor: c.bg,
      transitionColor: c.muted, stateLabelColor: c.fg, labelColor: c.fg, classText: c.fg,
      pieStrokeColor: c.bg, pieOuterStrokeColor: c.line, pieTitleTextColor: c.fg, pieSectionTextColor: c.fg, pieLegendTextColor: c.fg };
  }
  const kinds = { sequenceDiagram: "Sequence diagram", flowchart: "Flowchart", graph: "Flowchart", classDiagram: "Class diagram",
    stateDiagram: "State diagram", "stateDiagram-v2": "State diagram", erDiagram: "Entity relationship diagram", gantt: "Gantt chart",
    pie: "Pie chart", mindmap: "Mind map", timeline: "Timeline", journey: "User journey", gitGraph: "Git graph", quadrantChart: "Quadrant chart" };
  const kindOf = text => kinds[text.split("\n").map(line => line.trim()).find(line => line && !line.startsWith("%%"))?.split(/\s/)[0]] ?? "Diagram";
  function loadEngine() {
    return engine ??= new Promise((resolve, reject) => {
      const script = document.createElement("script");
      script.src = "mermaid.min.js";
      script.onload = resolve; script.onerror = () => reject(new Error("Diagram renderer unavailable."));
      document.head.append(script);
    });
  }
  function send(action, extra = {}) {
    const message = { kind: "thingy-diagram", action, ...extra };
    if (window.webkit?.messageHandlers?.diagram) window.webkit.messageHandlers.diagram.postMessage(message);
    else if (window.thingyDiagram?.postMessage) window.thingyDiagram.postMessage(JSON.stringify(message));
    else if (parent !== window) parent.postMessage(message, "*");
  }
  const resize = () => send("resize", { height: Math.ceil(document.querySelector("main").getBoundingClientRect().height) });
  new ResizeObserver(resize).observe(document.querySelector("main"));
  function encoded(text) {
    const bytes = new TextEncoder().encode(text);
    let binary = "";
    for (let i = 0; i < bytes.length; i += 8192) binary += String.fromCharCode(...bytes.subarray(i, i + 8192));
    return btoa(binary);
  }
  function fittedWidth() {
    if (!picture.naturalWidth || !picture.naturalHeight) return 0;
    const pad = 32;
    const availW = Math.max(1, stage.clientWidth - pad);
    const availH = Math.max(1, stage.clientHeight - pad);
    return Math.min(availW, availH * picture.naturalWidth / picture.naturalHeight);
  }
  /// A small drawing shows up to half as large again, as long as all of it stays in view.
  function sizeDrawing() {
    const scale = Math.max(1, Math.min(1.5, 560 / picture.naturalHeight));
    picture.style.width = `${Math.round(picture.naturalWidth * scale)}px`;
  }
  function fit() {
    if (!expanded || !picture.naturalWidth) return;
    const base = fittedWidth();
    picture.style.width = `${Math.max(1, base) * zoom}px`;
    updateZoomButtons();
  }
  function updateZoomButtons() {
    $("fit").textContent = `${Math.round(zoom * 100)}%`;
    $("fit").setAttribute("aria-pressed", String(Math.abs(zoom - 1) < 0.02));
    const base = fittedWidth();
    const actualZoom = base > 0 && picture.naturalWidth > 0 ? picture.naturalWidth / base : 1;
    $("actual").setAttribute("aria-pressed", String(Math.abs(zoom - actualZoom) < 0.02 && Math.abs(zoom - 1) >= 0.02));
  }
  function setZoom(value, clientX = null, clientY = null) {
    const next = Math.min(8, Math.max(0.25, value));
    if (!expanded || !picture.naturalWidth) { zoom = next; return; }

    let focus = null;
    if (clientX !== null && clientY !== null) {
      const stageRect = stage.getBoundingClientRect();
      const picRect = picture.getBoundingClientRect();
      if (picRect.width > 0 && picRect.height > 0) {
        focus = {
          vx: clientX - stageRect.left,
          vy: clientY - stageRect.top,
          rx: (clientX - picRect.left) / picRect.width,
          ry: (clientY - picRect.top) / picRect.height,
        };
      }
    }

    zoom = next;
    fit();

    if (focus) {
      const stageRect = stage.getBoundingClientRect();
      const picRect = picture.getBoundingClientRect();
      const targetX = picRect.left - stageRect.left + stage.scrollLeft + focus.rx * picRect.width;
      const targetY = picRect.top - stageRect.top + stage.scrollTop + focus.ry * picRect.height;
      stage.scrollTo(targetX - focus.vx, targetY - focus.vy);
    }
  }
  addEventListener("resize", fit);

  function parsePositiveLength(value) {
    if (typeof value !== "string") return NaN;
    const match = value.trim().match(/^(\d+(?:\.\d+)?)(?:px)?$/i);
    return match ? Number(match[1]) : NaN;
  }

  /// Whether a hex color is dark; null for one written another way.
  function isDark(color) {
    const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(color?.trim() ?? "")?.[1];
    if (!hex) return null;
    const [r, g, b] = (hex.length === 3 ? [...hex].map(c => c + c) : hex.match(/../g)).map(c => parseInt(c, 16));
    return 0.299 * r + 0.587 * g + 0.114 * b < 128;
  }
  /// Takes out the panel a drawing paints behind itself, so it sits on the chat. One made for the
  /// other brightness keeps it: its labels would not show without it.
  function dropPanel(root, [left, top, width, height]) {
    const first = [...root.children].find(node => !["title", "desc", "defs", "style", "metadata"].includes(node.localName));
    if (first?.localName !== "rect" || isDark(first.getAttribute("fill")) !== isDark(colors.bg)) return;
    const read = (name, start, size) => {
      const value = first.getAttribute(name);
      return value?.endsWith("%") ? start + parseFloat(value) / 100 * size : Number(value ?? start);
    };
    const spans = (at, length, start, size) => Math.abs(read(at, start, size) - start) <= size * 0.03 && read(length, 0, size) >= size * 0.94;
    if (spans("x", "width", left, width) && spans("y", "height", top, height)) first.remove();
  }
  function sanitizeSvg(raw, isDrawing) {
    const parse = text => new DOMParser().parseFromString(text, "image/svg+xml");
    let doc = parse(raw);
    // The namespace has to be there as the text is read. Added later, WebKit writes the shapes outside it.
    if (doc.documentElement.localName === "svg" && !doc.documentElement.namespaceURI) {
      doc = parse(raw.replace(/<svg(?=[\s/>])/, '<svg xmlns="http://www.w3.org/2000/svg"'));
    }
    if (doc.querySelector("parsererror")) throw new Error("Invalid SVG image.");
    const root = doc.documentElement;
    if (!root || root.localName !== "svg") throw new Error("Invalid SVG root.");

    // Exports must be self-contained, including when opened outside this page's CSP.
    for (const node of doc.querySelectorAll("script,foreignObject,image,iframe,object,embed,a,audio,video,canvas,link,meta,base")) {
      node.remove();
    }

    const internalRef = /^#[A-Za-z_][\w:.-]*$/;
    for (const node of doc.querySelectorAll("*")) {
      for (const attr of [...node.attributes]) {
        const externalUrl = /(?:@import|url\(\s*["']?\s*(?!#)[^)]*\))/i.test(attr.value);
        const badHref = /href$/i.test(attr.name) && !(isDrawing && internalRef.test(attr.value.trim()));
        if (/^on/i.test(attr.name) || badHref || externalUrl) node.removeAttribute(attr.name);
      }
    }

    for (const style of doc.querySelectorAll("style")) {
      style.textContent = style.textContent.replace(/@import[^;]*;?|url\(\s*["']?\s*(?!#)[^)]*\)/gi, "");
    }

    let box = root.getAttribute("viewBox")?.trim().split(/[\s,]+/).map(Number);
    if (!box || box.length !== 4 || !box.every(Number.isFinite) || box[2] <= 0 || box[3] <= 0) {
      const w = parsePositiveLength(root.getAttribute("width"));
      const h = parsePositiveLength(root.getAttribute("height"));
      if (isDrawing && Number.isFinite(w) && Number.isFinite(h) && w > 0 && h > 0) {
        box = [0, 0, w, h];
        root.setAttribute("viewBox", `0 0 ${w} ${h}`);
      } else {
        throw new Error("Invalid diagram size.");
      }
    }

    if (box[2] > 100000 || box[3] > 100000) throw new Error("Invalid diagram size.");
    root.setAttribute("width", String(Math.ceil(box[2])));
    root.setAttribute("height", String(Math.ceil(box[3])));
    const priorStyle = isDrawing ? (root.getAttribute("style") ?? "").trim() : "";
    const themeStyle = `background: ${colors.bg}; color: ${colors.fg}`;
    root.setAttribute("style", priorStyle ? `${themeStyle}; ${priorStyle}` : themeStyle);

    if (isDrawing) dropPanel(root, box);
    const title = isDrawing ? root.querySelector(":scope > title")?.textContent?.trim() ?? "" : "";
    return { markup: new XMLSerializer().serializeToString(root), title };
  }

  async function render(input) {
    if (typeof input.source !== "string") return;
    if (busy) { queued = input; return; }
    busy = true; png = ""; zoom = 1;
    setExports(false); closeMenu();
    source = input.source;
    format = input.format === "svg" ? "svg" : "mermaid";
    expanded = input.expanded === true;
    const isDrawing = format === "svg";
    $("png").textContent = input.desktop ? "Save image to Downloads" : "Save image";
    document.body.classList.toggle("expanded", expanded);
    document.body.classList.toggle("drawing", isDrawing);
    document.body.style.setProperty("--inset", `${expanded && Number.isFinite(input.inset) ? input.inset : 0}px`);
    $("expand").setAttribute("aria-label", expanded ? "Close" : "Expand");
    $("expand").title = expanded ? "Close" : "Expand";
    if (expanded) $("expand").innerHTML = '<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8"/></svg>';
    $("kind").textContent = isDrawing ? "Drawing" : kindOf(source);
    document.querySelector("main").setAttribute("aria-label", isDrawing ? "SVG drawing" : "Mermaid diagram");
    code.textContent = source;
    if (input.dark != null) document.documentElement.style.colorScheme = input.dark ? "dark" : "light";
    colors = paletteFor(input);
    for (const [key, value] of Object.entries(colors)) document.documentElement.style.setProperty(`--${key}`, value);

    try {
      const limit = isDrawing ? 100000 : 50000;
      if (!source.trim() || source.length > limit) throw new Error("Diagram is empty or too large.");
      // Configuration stays with the app. A Mermaid diagram cannot change its security or resource limits.
      if (!isDrawing && /%%\s*\{|^\s*---/.test(source)) throw new Error("Diagram configuration is not supported.");
      if (input.failed) throw new Error("Invalid diagram.");
      let image = isDrawing ? colorDrawing(source, drawingColors(input)) : input.svg;

      if (!isDrawing && (typeof image !== "string" || image.length > 4000000)) {
        await loadEngine();
        mermaid.initialize({ startOnLoad: false, securityLevel: "strict", theme: "base", look: "classic", htmlLabels: false,
          themeVariables: themeVariables(colors, input.dark !== false),
          flowchart: { htmlLabels: false }, sequence: { mirrorActors: false }, themeCSS: "rect.actor, .node rect, .note { rx: 6px; ry: 6px }", fontFamily: "system-ui, sans-serif", maxTextSize: 50000, maxEdges: 500,
          suppressErrorRendering: true, secure: ["secure", "securityLevel", "startOnLoad", "maxTextSize", "maxEdges", "htmlLabels", "theme", "fontFamily", "suppressErrorRendering"] });
        const rendered = await mermaid.render("diagram-render", source);
        image = rendered.svg;
      }

      const cleaned = sanitizeSvg(image, isDrawing);
      svg = cleaned.markup;
      if (cleaned.title) $("kind").textContent = cleaned.title;
      if (imageURL) URL.revokeObjectURL(imageURL);
      imageURL = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
      picture.src = imageURL;
      picture.alt = isDrawing
        ? (cleaned.title || "SVG drawing")
        : (source.match(/^\s*accTitle\s*:\s*(.+)$/m)?.[1] || "Mermaid diagram");
      await picture.decode();
      if (isDrawing && !expanded) sizeDrawing();
      stage.hidden = false; code.hidden = true; status.textContent = "";
      $("source").textContent = "Show source";
      setExports(true);
      fit();
      send("rendered", { svg, source, format });
    } catch (error) {
      svg = ""; stage.hidden = true; code.hidden = false;
      status.textContent = error.message === "Diagram configuration is not supported."
        ? error.message
        : (isDrawing ? "Could not render drawing. Source is shown below." : "Could not render diagram. Source is shown below.");
      send("error", { source, format });
    } finally {
      busy = false; resize();
      if (queued) { const next = queued; queued = null; void render(next); }
    }
  }
  // Native clients call this after the local page finishes loading. Source never enters HTML.
  window.renderDiagram = render;
  addEventListener("message", event => {
    if (event.source === parent && event.data?.kind === "thingy-diagram" && event.data.action === "render") render(event.data);
  });
  function setExports(enabled) { for (const id of ["tool-copy", "tool-save", "export", "copy-image", "png", "svg", "source"]) $(id).disabled = !enabled; }
  function openMenu(x, y) {
    menu.hidden = false;
    menu.style.left = `${Math.max(4, Math.min(x, innerWidth - menu.offsetWidth - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(y, innerHeight - menu.offsetHeight - 4))}px`;
    menu.querySelector("button").focus();
  }
  function closeMenu() { menu.hidden = true; $("export").setAttribute("aria-expanded", "false"); }
  $("export").onclick = () => {
    if (!menu.hidden) { closeMenu(); return; }

    const box = $("export").getBoundingClientRect();
    $("export").setAttribute("aria-expanded", "true");
    menu.hidden = false;
    openMenu(box.right - menu.offsetWidth, box.bottom + 4);
  };
  $("expand").onclick = () => send(expanded ? "close" : "expand");
  picture.onclick = () => { if (!expanded) send("expand"); };
  stage.addEventListener("dblclick", event => {
    if (!expanded || !svg || stage.hidden) return;
    if (Math.abs(zoom - 1) < 0.02) {
      const base = fittedWidth();
      const actualZoom = base > 0 && picture.naturalWidth > 0 ? picture.naturalWidth / base : 2;
      const target = actualZoom > 1.25 ? Math.min(4, actualZoom) : 2;
      setZoom(target, event.clientX, event.clientY);
    } else {
      setZoom(1);
      stage.scrollTo(0, 0);
    }
  });
  function toggleSource() {
    code.hidden = !code.hidden; stage.hidden = !code.hidden;
    $("source").textContent = code.hidden ? "Show source" : "Show picture"; resize();
  }
  $("tool-copy").onclick = () => imageAction(true);
  $("tool-save").onclick = () => imageAction(false);
  const baseName = () => format === "svg" ? "drawing" : "diagram";
  const saveSvg = () => { if (svg) send("save", { name: `${baseName()}.svg`, mime: "image/svg+xml", data: encoded(svg) }); };
  function pngData() {
    if (png) return png;
    const canvas = document.createElement("canvas");
    const scale = Math.min(2, 4096 / Math.max(picture.naturalWidth, picture.naturalHeight));
    canvas.width = Math.max(1, Math.ceil(picture.naturalWidth * scale));
    canvas.height = Math.max(1, Math.ceil(picture.naturalHeight * scale));
    const ctx = canvas.getContext("2d");
    ctx.fillStyle = colors.bg; ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(picture, 0, 0, canvas.width, canvas.height);
    return png = canvas.toDataURL("image/png").split(",")[1];
  }
  function imageAction(copy) {
    if (!svg || busy) return;
    closeMenu();

    try { send(copy ? "copy-image" : "save", { name: `${baseName()}.png`, mime: "image/png", data: pngData() }); }
    catch { status.textContent = copy ? "Could not copy image." : "Could not export PNG. Try SVG instead."; }
  }
  stage.addEventListener("contextmenu", event => {
    if (!svg || busy || stage.hidden) return;
    event.preventDefault(); openMenu(event.clientX, event.clientY);
  });
  menu.onclick = event => {
    const action = event.target.closest("[data-image-action]")?.dataset.imageAction;
    if (!action) return;
    closeMenu();
    if (action === "copy" || action === "save") imageAction(action === "copy");
    else if (action === "svg") saveSvg();
    else if (action === "source") toggleSource();
    else send("copy", { text: source });
  };
  addEventListener("pointerdown", event => { if (!menu.contains(event.target) && !$("export").contains(event.target)) closeMenu(); });
  addEventListener("blur", closeMenu);
  $("in").onclick = () => setZoom(zoom * 1.25);
  $("out").onclick = () => setZoom(zoom / 1.25);
  $("fit").onclick = () => { setZoom(1); stage.scrollTo(0, 0); };
  $("actual").onclick = () => {
    const base = fittedWidth();
    if (base > 0 && picture.naturalWidth > 0) setZoom(picture.naturalWidth / base);
  };
  stage.addEventListener("wheel", event => {
    if (!expanded) return;
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      setZoom(zoom * Math.exp(-event.deltaY * 0.01), event.clientX, event.clientY);
    }
  }, { passive: false });
  stage.addEventListener("gesturestart", event => {
    if (!expanded) return;
    event.preventDefault();
    pinch = 1;
  });
  stage.addEventListener("gesturechange", event => {
    if (!expanded || touches.size > 0) return;
    event.preventDefault();
    if (typeof event.scale === "number" && event.scale > 0) {
      setZoom(zoom * (event.scale / pinch), event.clientX ?? innerWidth / 2, event.clientY ?? innerHeight / 2);
      pinch = event.scale;
    }
  });
  stage.onpointerdown = event => {
    if (!expanded) return;
    if (event.pointerType === "touch") {
      touches.set(event.pointerId, { x: event.clientX, y: event.clientY });
      stage.setPointerCapture(event.pointerId);
      return;
    }
    if (event.pointerType !== "mouse" || event.button !== 0) return;
    drag = { x: event.clientX, y: event.clientY, left: stage.scrollLeft, top: stage.scrollTop };
    stage.classList.add("dragging");
    stage.setPointerCapture(event.pointerId);
  };
  stage.onpointermove = event => {
    if (touches.has(event.pointerId)) {
      const before = [...touches.values()];
      touches.set(event.pointerId, { x: event.clientX, y: event.clientY });
      const after = [...touches.values()];
      if (before.length === 2 && after.length === 2) {
        const gap = p => Math.hypot(p[0].x - p[1].x, p[0].y - p[1].y);
        const mid = p => ({ x: (p[0].x + p[1].x) / 2, y: (p[0].y + p[1].y) / 2 });
        const from = mid(before), to = mid(after), start = gap(before);
        stage.scrollBy(from.x - to.x, from.y - to.y);
        if (start > 0) setZoom(zoom * (gap(after) / start), to.x, to.y);
      } else if (before.length === 1 && after.length === 1) {
        stage.scrollBy(before[0].x - after[0].x, before[0].y - after[0].y);
      }
      return;
    }
    if (drag) stage.scrollTo(drag.left + drag.x - event.clientX, drag.top + drag.y - event.clientY);
  };
  stage.onpointerup = stage.onpointercancel = event => {
    touches.delete(event.pointerId);
    if (drag) { drag = null; stage.classList.remove("dragging"); }
  };
  addEventListener("keydown", event => {
    if (!menu.hidden) {
      if (event.key === "Escape" || event.key === "Tab") { event.preventDefault(); closeMenu(); $("export").focus(); return; }

      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const buttons = [...menu.querySelectorAll("button")];
        const at = buttons.indexOf(document.activeElement);
        buttons[(at + (event.key === "ArrowDown" ? 1 : buttons.length - 1)) % buttons.length].focus(); return;
      }
    }

    if ((event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey && !event.isComposing
      && ["c", "s"].includes(event.key.toLowerCase()) && svg && !stage.hidden && !getSelection()?.toString()) {
      event.preventDefault(); event.stopPropagation(); imageAction(event.key.toLowerCase() === "c");
    } else if (expanded && event.key === "Escape") send("close");
    else if (expanded && !stage.hidden && !event.metaKey && !event.ctrlKey && !event.altKey) {
      if (event.key === "+" || event.key === "=") { event.preventDefault(); setZoom(zoom * 1.25); }
      else if (event.key === "-") { event.preventDefault(); setZoom(zoom / 1.25); }
      else if (event.key === "0") { event.preventDefault(); setZoom(1); stage.scrollTo(0, 0); }
    }
  });
  send("ready");
})();

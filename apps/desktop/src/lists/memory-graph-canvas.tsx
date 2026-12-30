import cytoscape, { type Core, type ElementDefinition, type EventObjectNode, type EventObjectEdge } from "cytoscape";
import { useLayoutEffect, useRef } from "react";
import { colors, type VisibleGraph } from "./memory-graph-state.ts";

function elements(visible: VisibleGraph, focus: string | null): ElementDefinition[] {
  const result: ElementDefinition[] = [];
  const total = Math.max(1, visible.nodes.length);
  for (const node of visible.nodes) {
    const label = node.name.length > 32 ? node.name.slice(0, 31) + "…" : node.name;
    const angle = result.length * 2 * Math.PI / total;
    const radius = node.id === focus ? 0 : 240;
    const position = { x: 320 + Math.cos(angle) * radius, y: 320 + Math.sin(angle) * radius };
    const size = node.kind === "fact"
      ? 18
      : Math.round(Math.max(24, Math.min(40, 22 + Math.log2(node.facts.length + 1) * 3)));
    result.push({
      group: "nodes",
      position,
      data: { id: node.id, label, color: colors[node.kind], size },
      classes: node.kind,
    });
  }
  for (const edge of visible.edges) {
    const weight = Number(Math.min(4.5, 1.5 + Math.log2(edge.count + 1) * 0.7).toFixed(2));
    result.push({
      group: "edges",
      data: {
        id: edge.id,
        source: edge.from,
        target: edge.to,
        label: edge.label,
        weight,
      },
    });
  }
  return result;
}

function fit(cy: Core) {
  cy.fit(undefined, cy.height() < 370 ? 18 : 46);
  if (cy.zoom() > 1.3) { cy.zoom(1.3); cy.center(); }
}

export function GraphCanvas({ visible, active, full, select }: {
  visible: VisibleGraph; active: string; full: boolean; select(id: string): void;
}) {
  const container = useRef<HTMLDivElement>(null);
  const instance = useRef<Core | null>(null);
  const focus = full ? null : active;
  useLayoutEffect(() => {
    const host = container.current;
    if (!host) return;
    const skin = getComputedStyle(host);
    const color = (key: string) => skin.getPropertyValue("--" + key).trim();
    const items = elements(visible, focus);
    const nodeCount = visible.nodes.length;
    const layout = focus !== null && nodeCount <= 16 ? {
      name: "concentric" as const, fit: false, minNodeSpacing: 92, startAngle: Math.PI * 1.25,
      concentric: (n: cytoscape.NodeSingular) => n.id() === focus ? 2 : 1, levelWidth: () => 1,
    } : items.length < 500 ? {
      name: "cose" as const, fit: false, animate: false, randomize: false, numIter: 350, initialTemp: 60, coolingFactor: 0.96, nodeDimensionsIncludeLabels: true,
      idealEdgeLength: () => 115, nodeRepulsion: () => 75000, edgeElasticity: () => 260, componentSpacing: 54,
    } : { name: "grid" as const, fit: false, spacingFactor: 2, avoidOverlap: true, nodeDimensionsIncludeLabels: true };
    const cy = cytoscape({
      container: host, elements: items, minZoom: 0.05, maxZoom: 3, boxSelectionEnabled: false,
      autounselectify: true, hideEdgesOnViewport: items.length > 1000,
      layout,
      style: [
        { selector: "node", style: {
          "background-color": "data(color)", width: "data(size)", height: "data(size)", label: "data(label)",
          "text-valign": "bottom", "text-margin-y": 9, "font-size": 13, "font-weight": 600,
          "text-wrap": "wrap", "text-max-width": "122px", color: color("fg"), "font-family": "system-ui",
          "text-background-color": color("surface"), "text-background-opacity": 0.92, "text-background-padding": "3px",
          "min-zoomed-font-size": 7, "text-events": "yes",
        } },
        { selector: "node.fact", style: { shape: "round-rectangle", width: 18, height: 18, "font-size": 11, "font-weight": 400 } },
        { selector: "node.active", style: {
          width: 46, height: 46, "border-width": 3, "border-color": color("fg"), "font-size": 15,
          "underlay-color": "data(color)", "underlay-shape": "ellipse", "underlay-opacity": 0.16, "underlay-padding": 10,
        } },
        { selector: "edge", style: {
          width: "data(weight)", "line-color": color("muted"), "target-arrow-shape": "triangle",
          "target-arrow-color": color("muted"), "curve-style": "bezier", "control-point-step-size": 55,
          label: "data(label)", "text-rotation": focus !== null && nodeCount <= 16 ? "none" : "autorotate", color: color("fg"), "font-size": 11,
          "font-family": "system-ui", "min-zoomed-font-size": 8, "text-events": "yes",
          "text-background-opacity": 1, "text-background-color": color("surface"), "text-background-padding": "4px",
          "text-wrap": "ellipsis", "text-max-width": "130px",
        } },
        { selector: "edge.active", style: { "line-color": color("link"), "target-arrow-color": color("link") } },
      ],
    });
    instance.current = cy;
    cy.on("tap", "node", (event: EventObjectNode) => select(event.target.id()));
    cy.on("tap", "edge", (event: EventObjectEdge) => {
      const source = event.target.source().id();
      const target = event.target.target().id();
      select(source === active ? target : source);
    });
    if (focus !== null && nodeCount <= 16) {
      const center = cy.getElementById(focus).position();
      cy.nodes().filter(n => n.position().y < center.y - 20)
        .style({ "text-valign": "top", "text-margin-y": -9 });
    }
    if (items.length < 100) {
      fit(cy);
      const scale = Math.min(1.6, Math.max(1, 0.96 / cy.zoom()));
      if (scale > 1) {
        cy.nodes().style({ "font-size": 13 * scale, "text-max-width": 115 * scale });
        cy.edges().style({ "font-size": 11 * scale, "text-max-width": 115 * scale });
      }
    }
    const resize = new ResizeObserver(() => { cy.resize(); fit(cy); });
    resize.observe(host);
    fit(cy);
    return () => { resize.disconnect(); cy.destroy(); instance.current = null; };
  }, [visible, focus, select]);

  useLayoutEffect(() => {
    const cy = instance.current;
    if (!cy) return;
    cy.elements().removeClass("active");
    const node = cy.getElementById(active);
    node.addClass("active");
    node.connectedEdges().addClass("active");
  }, [active, visible, focus]);

  function zoom(by: number) {
    const cy = instance.current;
    if (cy) cy.zoom({ level: cy.zoom() * by, renderedPosition: { x: cy.width() / 2, y: cy.height() / 2 } });
  }

  return <section className="mg-map" aria-label="Memory network">
    <div className="mg-canvas" ref={container} />
    <div className="mg-tabs mg-zoom">
      <button aria-label="Zoom out" onClick={() => zoom(0.75)}>-</button>
      <button onClick={() => { if (instance.current) fit(instance.current); }}>Fit</button>
      <button aria-label="Zoom in" onClick={() => zoom(1.33)}>+</button>
    </div>
  </section>;
}

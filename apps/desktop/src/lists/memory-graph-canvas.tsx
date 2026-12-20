import cytoscape, { type Core, type ElementDefinition, type EventObjectNode, type EventObjectEdge } from "cytoscape";
import { useLayoutEffect, useRef } from "react";
import { colors, type Graph } from "./memory-graph-state.ts";

function elements(graph: Graph, focus: string | null): ElementDefinition[] {
  const edges = focus === null ? graph.edges : graph.nodes.get(focus)?.facts ?? [];
  const visible = new Set(edges.flatMap(edge => [edge.from, edge.to]));
  const result: ElementDefinition[] = [];
  for (const id of visible) {
    const node = graph.nodes.get(id);
    if (!node) continue;
    const label = node.name.length > 32 ? node.name.slice(0, 31) + "…" : node.name;
    const angle = result.length * 2 * Math.PI / visible.size;
    const position = { x: 320 + Math.cos(angle) * 260, y: 320 + Math.sin(angle) * 260 };
    result.push({ group: "nodes", position, data: { id, label, color: colors[node.kind] }, classes: node.kind });
  }
  for (const edge of edges) {
    result.push({ group: "edges", data: {
      id: "edge:" + edge.link.id, source: edge.from, target: edge.to, label: edge.link.predicate,
    } });
  }
  return result;
}

function fit(cy: Core) {
  cy.fit(undefined, cy.height() < 370 ? 18 : 46);
  if (cy.zoom() > 1.3) { cy.zoom(1.3); cy.center(); }
}

export function GraphCanvas({ graph, active, full, select }: {
  graph: Graph; active: string; full: boolean; select(id: string): void;
}) {
  const container = useRef<HTMLDivElement>(null);
  const instance = useRef<Core | null>(null);
  const focus = full ? null : active;
  useLayoutEffect(() => {
    const host = container.current;
    if (!host) return;
    const skin = getComputedStyle(host);
    const color = (key: string) => skin.getPropertyValue("--" + key).trim();
    const items = elements(graph, focus);
    const cy = cytoscape({
      container: host, elements: items, minZoom: 0.015, maxZoom: 3, boxSelectionEnabled: false,
      autounselectify: true, hideEdgesOnViewport: items.length > 1000,
      layout: focus !== null ? {
        name: "concentric", fit: false, minNodeSpacing: 168, startAngle: Math.PI * 1.25,
        concentric: n => n.id() === focus ? 2 : 1, levelWidth: () => 1,
      } : items.length < 400 ? {
        name: "cose", fit: false, animate: false, randomize: false, numIter: 350, initialTemp: 60, coolingFactor: 0.96, nodeDimensionsIncludeLabels: true,
        idealEdgeLength: () => 100, nodeRepulsion: () => 95000, edgeElasticity: () => 300, componentSpacing: 54,
      } : { name: "grid", fit: false, spacingFactor: 2, avoidOverlap: true, nodeDimensionsIncludeLabels: true },
      style: [
        { selector: "node", style: {
          "background-color": "data(color)", width: 30, height: 30, label: "data(label)",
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
          width: 1.5, "line-color": color("muted"), "target-arrow-shape": "triangle",
          "target-arrow-color": color("muted"), "curve-style": "bezier", "control-point-step-size": 65,
          label: "data(label)", "text-rotation": focus !== null && items.length < 12 ? "none" : "autorotate", color: color("fg"), "font-size": 11,
          "font-family": "system-ui", "min-zoomed-font-size": 8, "text-events": "yes",
          "text-background-opacity": 1, "text-background-color": color("surface"), "text-background-padding": "4px",
          "text-wrap": "ellipsis", "text-max-width": "120px",
        } },
        { selector: "edge.active", style: { "line-color": color("link"), "target-arrow-color": color("link"), width: 2 } },
      ],
    });
    instance.current = cy;
    cy.on("tap", "node", (event: EventObjectNode) => select(event.target.id()));
    cy.on("tap", "edge", (event: EventObjectEdge) => select(event.target.source().id()));
    if (focus !== null) {
      const center = cy.getElementById(focus).position();
      cy.nodes().filter(n => n.position().y < center.y - 20)
        .style({ "text-valign": "top", "text-margin-y": -9 });
    }
    if (items.length < 100) {
      fit(cy);
      const scale = Math.min(1.6, Math.max(1, 0.96 / cy.zoom()));
      if (scale > 1) {
        cy.nodes().style({ "font-size": 13 * scale, "text-max-width": 115 * scale });
        cy.edges().style({ "font-size": 11 * scale, "text-max-width": 95 * scale });
      }
    }
    const resize = new ResizeObserver(() => { cy.resize(); fit(cy); });
    resize.observe(host);
    fit(cy);
    return () => { resize.disconnect(); cy.destroy(); instance.current = null; };
  }, [graph, focus, select]);

  useLayoutEffect(() => {
    const cy = instance.current;
    if (!cy) return;
    cy.elements().removeClass("active");
    const node = cy.getElementById(active);
    node.addClass("active");
    node.connectedEdges().addClass("active");
  }, [active, graph, focus]);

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

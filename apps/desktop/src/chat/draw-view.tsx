// The page a drawing is made on: white paper, pens, and the ways into a message.
import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import { useStore } from "zustand";
import { Icon } from "../ui/icons.tsx";
import { paintStroke } from "./draw-paint.ts";
import { addStroke, clearDrawing, COLORS, drawing, fitScale, redo, SIZES, undo, type Point, type Size, type Stroke, type Tool } from "./draw-state.ts";

export function DrawPage({ close, add, send }: { close(): void; add(): void; send(): void }) {
  const { strokes, past, future } = useStore(drawing);
  const [tool, setTool] = useState<Tool>("pen");
  const [color, setColor] = useState<string>(COLORS[0].value);
  const [size, setSize] = useState<number>(SIZES[1].value);
  const drawn = strokes.some(stroke => stroke.tool === "pen");

  return <>
    <header className="dw-head">
      <button type="button" className="dw-act" aria-label="Close" title="Close" onClick={close}><Icon name="cross" /></button>
      <b>Draw</b>
      <button type="button" className="dw-act" aria-label="Undo" title="Undo" disabled={!past.length} onClick={undo}><Icon name="undo" /></button>
      <button type="button" className="dw-act" aria-label="Redo" title="Redo" disabled={!future.length} onClick={redo}><Icon name="redo" /></button>
      <button type="button" className="dw-act" aria-label="Clear" title="Clear" disabled={!strokes.length} onClick={clearDrawing}><Icon name="remove" size={16} /></button>
    </header>
    <Paper strokes={strokes} pen={{ tool, color, size }} />
    <div className="dw-pens">
      <div role="group" aria-label="Color">{COLORS.map(({ name, value }) => <button key={value} type="button" className="dw-pen" aria-label={name} title={name} aria-pressed={tool === "pen" && color === value} onClick={() => { setTool("pen"); setColor(value); }}><i style={{ background: value }} /></button>)}
        <button type="button" className="dw-pen" aria-label="Eraser" title="Eraser" aria-pressed={tool === "eraser"} onClick={() => setTool("eraser")}><Icon name="eraser" /></button></div>
      <div role="group" aria-label="Size">{SIZES.map(({ name, value }) => <button key={value} type="button" className="dw-pen" aria-label={name} title={name} aria-pressed={size === value} onClick={() => setSize(value)}><i className="dot" style={{ width: value, height: value }} /></button>)}</div>
    </div>
    <footer className="dw-foot">
      <button type="button" className="dbtn" disabled={!drawn} onClick={add}>Add to message</button>
      <button type="button" className="dbtn pri" disabled={!drawn} onClick={send}>Send</button>
    </footer>
  </>;
}

/// The paper. The strokes made are painted once under the one being drawn.
function Paper({ strokes, pen }: { strokes: readonly Stroke[]; pen: Pick<Stroke, "tool" | "color" | "size"> }) {
  const paper = useRef<HTMLDivElement>(null), made = useRef<HTMLCanvasElement>(null), top = useRef<HTMLCanvasElement>(null);
  const current = useRef<{ pointer: number; stroke: Stroke } | null>(null);
  const [area, setArea] = useState<Size | null>(null);
  // A stroke stays on the paper, so making one never changes the scale; a new paper size or an undo can.
  const scale = area ? fitScale(strokes, area) : 1;

  useEffect(() => {
    const el = paper.current;
    if (!el) return;
    const resized = new ResizeObserver(() => setArea({ width: el.clientWidth, height: el.clientHeight }));
    resized.observe(el);
    return () => resized.disconnect();
  }, []);

  useLayoutEffect(() => {
    if (!area) return;
    for (const canvas of [made.current, top.current]) if (canvas) { canvas.width = Math.round(area.width * devicePixelRatio); canvas.height = Math.round(area.height * devicePixelRatio); }
    const cx = context(made.current, scale);
    if (cx) for (const stroke of strokes) paintStroke(cx, stroke);
  }, [strokes, area, scale]);

  const at = (event: globalThis.PointerEvent, box: DOMRect): Point => {
    const x = Math.min(Math.max(event.clientX - box.left, 0), box.width), y = Math.min(Math.max(event.clientY - box.top, 0), box.height);
    return [x / scale, y / scale, event.pressure];
  };

  const begin = (event: PointerEvent<HTMLDivElement>) => {
    // One pen at a time: a second finger or a resting palm draws nothing.
    if (current.current || event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    current.current = { pointer: event.pointerId, stroke: { ...pen, pressed: event.pointerType === "pen", points: [at(event.nativeEvent, event.currentTarget.getBoundingClientRect())] } };
    paintCurrent();
  };
  const move = (event: PointerEvent<HTMLDivElement>) => {
    const drawn = current.current;
    if (drawn?.pointer !== event.pointerId) return;
    const box = event.currentTarget.getBoundingClientRect(), steps = event.nativeEvent.getCoalescedEvents?.() ?? [];
    const points = (steps.length ? steps : [event.nativeEvent]).map(step => at(step, box));
    drawn.stroke = { ...drawn.stroke, points: [...drawn.stroke.points, ...points] };
    paintCurrent();
  };
  const end = (event: PointerEvent<HTMLDivElement>) => {
    const drawn = current.current;
    if (drawn?.pointer !== event.pointerId) return;
    current.current = null;
    addStroke(drawn.stroke);
  };
  // The phone took the touch for a gesture of its own, such as Back.
  const cancel = (event: PointerEvent<HTMLDivElement>) => {
    if (current.current?.pointer !== event.pointerId) return;
    current.current = null;
    context(top.current, scale);
  };
  const paintCurrent = () => {
    const cx = context(top.current, scale);
    if (cx && current.current) paintStroke(cx, current.current.stroke);
  };

  return <div className="dw-paper" ref={paper} role="img" aria-label="Paper to draw on" data-tool={pen.tool} onPointerDown={begin} onPointerMove={move} onPointerUp={end} onPointerCancel={cancel}>
    <canvas ref={made} /><canvas ref={top} />
    {!strokes.length && <span className="dw-hint">Draw here</span>}
  </div>;
}

/// `canvas`'s context, wiped, in the paper's units. Its own size gives its density:
/// the screen's can change under it, when the window moves to another one.
function context(canvas: HTMLCanvasElement | null, scale: number) {
  const cx = canvas?.getContext("2d") ?? null;
  if (!canvas || !cx) return null;
  cx.setTransform(1, 0, 0, 1, 0, 0);
  cx.clearRect(0, 0, canvas.width, canvas.height);
  const density = canvas.width / Math.max(1, canvas.clientWidth);
  cx.setTransform(density * scale, 0, 0, density * scale, 0, 0);
  return cx;
}

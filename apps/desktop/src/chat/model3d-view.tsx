// A 3D model in the side panel, with its animation when it has one. Loaded
// with the first model opened, as three.js is large.
import { useEffect, useRef, useState } from "react";
import { CANNOT_SHOW } from "./panel-state.ts";
import { mountModel, type Animation, type ModelView } from "./model3d.ts";

type State = { kind: "drawing" } | { kind: "drawn"; view: ModelView } | { kind: "failed"; message: string };

export default function ModelStage({ bytes, extension, held }: { bytes: Uint8Array<ArrayBuffer>; extension: string; held: boolean }) {
  const stage = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<State>({ kind: "drawing" });

  useEffect(() => {
    const box = stage.current;
    if (!box) return;
    let active = true, view: ModelView | null = null;

    mountModel(box, bytes.slice().buffer, extension, held).then(mounted => {
      if (!active) return mounted.dispose();
      view = mounted;
      setState({ kind: "drawn", view });
    }, (error: unknown) => {
      console.warn("drawing a model:", error);
      if (active) setState({ kind: "failed", message: error instanceof Error && error.message.startsWith("It needs") ? error.message : held ? CANNOT_SHOW : "Could not draw this model. Try opening it in another app." });
    });
    return () => { active = false; view?.dispose(); };
  }, [bytes, extension, held]);

  return <div className="cc-model">
    <div className="cc-model-stage" ref={stage} data-owns-touch="">
      {state.kind === "drawing" && <div className="dmuted dcenter dfill cc-beside-note" role="status">Drawing the model...</div>}
      {state.kind === "failed" && <div className="dmuted dcenter dfill cc-beside-note" role="alert">{state.message}</div>}
    </div>
    {state.kind === "drawn" && <div className="cc-model-acts">
      {state.view.anim ? <Clips animation={state.view.anim} /> : <span className="dmuted">{state.view.triangles.toLocaleString()} triangles</span>}
      <button type="button" className="dbtn small" onClick={state.view.reset}>Reset view</button>
    </div>}
  </div>;
}

function Clips({ animation }: { animation: Animation }) {
  const [, redraw] = useState(0);
  useEffect(() => {
    animation.onchange = () => redraw(turn => turn + 1);
    return () => { animation.onchange = () => {}; };
  }, [animation]);
  const clip = animation.clips[animation.clip];

  return <div className="cc-model-clip">
    <button type="button" className="dbtn small" onClick={() => animation.play(!animation.playing)}>{animation.playing ? "Pause" : "Play"}</button>
    {animation.clips.length > 1 && <select className="dchip" aria-label="Animation" value={animation.clip} onChange={event => animation.select(Number(event.currentTarget.value))}>
      {animation.clips.map((each, at) => <option key={at} value={at}>{each.name}</option>)}
    </select>}
    <input type="range" className="dseek" aria-label="Animation time" min={0} max={clip.duration} step="any" value={Math.min(animation.time(), clip.duration)} onChange={event => animation.seek(Number(event.currentTarget.value))} />
  </div>;
}

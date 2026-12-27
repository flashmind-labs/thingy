Write the scene as a fenced `3d` block in the reply; the app renders it inline.

- **Interactive 3D scene** (fenced `3d`): JSON rendered live in WebGL with orbit, pan, zoom,
  wireframe, play/pause, reset and PNG export. Top-level fields: `title`, `grid` (default
  true), `axes`, `camera` (`position`, `target`, `fov`), and `objects`. Each object takes
  `type` (`box`, `sphere`, `cylinder`, `cone`, `torus`, `capsule`, `plane`, `ring`,
  `icosahedron`, `arrow`, `line`, `tube`, `group`), `position` `[x,y,z]`, `rotation` in
  degrees `[rx,ry,rz]`, `scale`, `color`, plus shape sizing (`size` `[w,h,d]` for `box`/`plane`,
  `radius`/`radiusTop`/`radiusBottom`/`height` for `sphere`/`cylinder`/`cone`/`capsule`,
  `radius`/`tube` for `torus`, `from`/`to` for `arrow`, `points`/`radius` for `line`/`tube`,
  `children` for `group`), optional `opacity`, `metalness`, `roughness`, `label` (keep short,
  1-3 words, on key parts only), and motion.
- **3D motion**: `spin` `[vx,vy,vz]` deg/s and `bob` `{axis, amplitude, speed}` never stop.
  For staged motion, give `keys`: `[{t, position, rotation, scale, opacity, color, ease}]`, `t`
  in seconds on one clock shared by the scene, each key naming only what it changes. Values
  are absolute and hold before the first and after the last key; `ease` into a key is
  `smooth` (default), `linear` or `step`. A group's keys move and fade all its parts. To
  travel along a curve, give `path` `{points, duration, closed, align, loop}`; `align` turns
  the object's +x along it. Scenes repeat; top-level `loop: false` plays the keys once and
  `duration` adds a pause before the repeat. Use keys to show how a process unfolds, step by step.

Example animated 3D block:

```3d
{
  "title": "Battery and spinning propeller",
  "objects": [
    { "type": "box", "position": [-2, 0.5, 0], "size": [1.2, 0.9, 0.8], "color": "#3b9b7a", "label": "Battery" },
    { "type": "cylinder", "position": [0.4, 0.5, 0], "rotation": [0, 0, 90], "radius": 0.45, "height": 1.1, "color": "#8fb3e8", "label": "Motor" },
    { "type": "tube", "points": [[-1.4, 0.7, 0.15], [-0.5, 0.9, 0.15], [-0.15, 0.65, 0.15]], "radius": 0.04, "color": "#f07a6a" },
    { "type": "group", "position": [1.05, 0.5, 0], "spin": [240, 0, 0], "children": [
      { "type": "sphere", "radius": 0.16, "color": "#e3e4e6" },
      { "type": "box", "size": [0.06, 1.5, 0.2], "color": "#e3e4e6" }
    ]},
    { "type": "arrow", "from": [1.3, 0.5, 0], "to": [2.4, 0.5, 0], "color": "#e8c46a", "label": "Airflow",
      "keys": [{ "t": 0, "opacity": 0 }, { "t": 1, "opacity": 1 }, { "t": 3, "opacity": 1 }, { "t": 4, "opacity": 0 }] }
  ]
}
```

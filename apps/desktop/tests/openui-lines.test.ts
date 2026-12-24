import assert from "node:assert/strict";
import test from "node:test";
import { linePlot } from "../src/ui/openui-lines.ts";

test("a line of quote points is drawn over time, in order", () => {
  const plot = linePlot([{ name: "AAPL", points: [{ time: 2000, value: 11 }, { time: 1000, value: 10 }] }], []);
  assert.deepEqual(plot, { x: "time", categories: [], series: [{ name: "AAPL", points: [{ x: 1000, y: 10 }, { x: 2000, y: 11 }] }] });
});

test("a date without an hour is that day for the reader", () => {
  const plot = linePlot([{ name: "Weight", points: [{ time: "2026-03-02", value: 70 }, { time: "2026-03-02T10:00:00Z", value: 71 }] }], []);
  assert.deepEqual(plot?.series[0]?.points.map(point => point.x).sort((a, b) => a - b), [new Date(2026, 2, 2).getTime(), Date.UTC(2026, 2, 2, 10)].sort((a, b) => a - b));
});

test("plain numbers take the labels, and a number where one runs out", () => {
  const plot = linePlot([{ name: "Rain", points: [3, null, 5] }], ["Mon", "Tue"]);
  assert.deepEqual(plot, { x: "category", categories: ["Mon", "Tue", "3"], series: [{ name: "Rain", points: [{ x: 0, y: 3 }, { x: 2, y: 5 }] }] });
});

test("points that cannot be read are left out, and none at all is no chart", () => {
  assert.equal(linePlot([], []), null);
  assert.equal(linePlot([{ name: "Empty", points: [] }], ["Mon"]), null);
  assert.equal(linePlot([{ name: "Bad", points: [{ time: "soon", value: 1 }, { time: 1, value: "2" }, "x", NaN] }], []), null);
});

import test from "node:test";
import assert from "node:assert/strict";
import { CHART_H, CHART_LABEL_LINE_H, niceTicks, plotScale, type Chart } from "../src/chat/charts.ts";

const fixedMeasure = (charWidth: number) => (text: string) => text.length * charWidth;

function spendingChart(): Chart {
  const categories = [
    "Groceries",
    "Dining",
    "Utilities + phone",
    "Subscriptions",
    "Local transport",
    "Medical + pharmacy",
    "Other discretionary",
  ];
  const values = [1000, 800, 500, 300, 300, 500, 1600];
  return {
    title: "2027 monthly spending caps",
    kind: "bar",
    x: "category",
    categories,
    unit: "AED",
    series: [{ name: "Cap", points: values.map((y, x) => ({ x, y })) }],
    stock: null,
    source: "Proposed 2027 budget breakdown; totals AED 5,000/month",
  };
}

test("niceTicks picks a denser step instead of dropping to two ticks", () => {
  const { ticks, digits } = niceTicks(0, 1696, 3);
  assert.deepEqual(ticks, [0, 500, 1000, 1500]);
  assert.equal(digits, 0);

  const quarter = niceTicks(0, 10, 4);
  assert.deepEqual(quarter.ticks, [0, 2.5, 5, 7.5, 10]);
  assert.equal(quarter.digits, 1);
});

test("layoutCategoryLabels wraps long bar labels into disjoint two-line boxes", () => {
  const measure = fixedMeasure(5.5);
  const chart = spendingChart();
  const scale = plotScale(chart, new Set(), 600, measure);

  assert.equal(scale.categoryAxis.labels.length, chart.categories.length);
  assert.equal(scale.categoryAxis.lineCount, 2);
  assert.equal(scale.H, CHART_H + CHART_LABEL_LINE_H);

  const bounds = scale.categoryAxis.labels.map(label => {
    const width = Math.max(...label.lines.map(measure));
    return { left: label.x - width / 2, right: label.x + width / 2, lines: label.lines };
  });

  for (let i = 0; i < bounds.length; i++) {
    assert.ok(bounds[i].left >= -1e-6, `label ${i} overflows left: ${bounds[i].left}`);
    assert.ok(bounds[i].right <= scale.plotW + 1e-6, `label ${i} overflows right: ${bounds[i].right} > ${scale.plotW}`);
    if (i > 0) {
      assert.ok(bounds[i].left - bounds[i - 1].right >= 5.5, `labels ${i - 1} and ${i} collide`);
    }
  }
});

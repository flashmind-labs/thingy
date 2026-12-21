import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { chromium, webkit } from "playwright";
const engine = process.env.DIAGRAM_ENGINE === "webkit" ? webkit : chromium;
let browser;
before(async () => { browser = await engine.launch({ executablePath: process.env.DIAGRAM_BROWSER }); });
after(async () => { await browser?.close(); });
async function pageFor(t, source, expanded = false, extra = {}) {
  const page = await browser.newPage();
  t.after(() => page.close());
  await page.addInitScript(() => { window.messages = []; window.thingyDiagram = { postMessage: text => window.messages.push(JSON.parse(text)) }; });
  await page.goto(new URL("../assets/index.html", import.meta.url).href);
  await page.evaluate(input => window.renderDiagram(input), { source, expanded, ...extra });
  return page;
}
async function scenePageFor(t, source, expanded = false) {
  const page = await browser.newPage();
  t.after(() => page.close());
  await page.addInitScript(() => { window.messages = []; window.thingyDiagram = { postMessage: text => window.messages.push(JSON.parse(text)) }; });
  await page.goto(new URL("../assets/scene3d.html", import.meta.url).href);
  await page.evaluate(input => window.renderScene3D(input), { source, expanded });
  return page;
}
for (const [type, source] of Object.entries({
  flowchart: 'flowchart LR\n A[Write change] --> B[Run checks]',
  sequence: 'sequenceDiagram\n Alice->>Bob: Hello',
  class: 'classDiagram\n Animal <|-- Duck',
  state: 'stateDiagram-v2\n [*] --> Ready',
  pie: 'pie\n "Done" : 12\n "Pending" : 3',
  mindmap: 'mindmap\n root((Project))\n  Build\n  Review',
})) test(`renders ${type} offline and exports SVG`, async t => {
  const page = await pageFor(t, source);
  await assert.doesNotReject(() => page.locator('#picture').waitFor({state:'visible', timeout:10000}));
  await page.locator('#export').click(); await page.locator('#svg').click();
  const saved = await page.evaluate(() => window.messages.find(m => m.action === 'save'));
  assert.equal(saved.mime, 'image/svg+xml');
  const svg = Buffer.from(saved.data, 'base64').toString();
  assert.match(svg, /<svg/);
  assert.doesNotMatch(svg, /<foreignObject|<script|<image/);
});
test('PNG export, expansion, source and copying', async t => {
  const source = 'flowchart LR\n A[Unicode café] --> B[Done]';
  const page = await pageFor(t, source, true);
  await page.locator('#export').click(); await page.locator('#png').click();
  await page.waitForFunction(() => window.messages.some(m => m.action === 'save'));
  const saved = await page.evaluate(() => window.messages.find(m => m.action === 'save'));
  const png = Buffer.from(saved.data, 'base64');
  assert.equal(png.subarray(1,4).toString(), 'PNG');
  assert.ok(png.readUInt32BE(16) <= 4096 && png.readUInt32BE(20) <= 4096);
  const before = await page.locator('#picture').evaluate(img => img.clientWidth);
  await page.getByRole('button', {name:'Zoom in'}).click();
  assert.ok(await page.locator('#picture').evaluate(img => img.clientWidth) > before);
  await page.locator('#source').click();
  assert.equal(await page.locator('#code').textContent(), source);
  await page.locator('#copy').click();
  assert.equal(await page.evaluate(() => window.messages.find(m => m.action === 'copy').text), source);
  await page.locator('#expand').click();
  assert.ok(await page.evaluate(() => window.messages.some(m => m.action === 'close')));
});

for (const source of ['not a diagram', '%%{init: {"securityLevel":"loose"}}%%\nflowchart LR\n A-->B', '---\nconfig: {}\n---\nflowchart LR\n A-->B', 'x'.repeat(50001)]) {
  test('invalid or configurable diagram falls back to source', async t => {
    const page = await pageFor(t, source);
    assert.equal(await page.locator('#code').textContent(), source);
    assert.equal(await page.locator('#code').isVisible(), true);
    assert.equal(await page.locator('#svg').isDisabled(), true);
  });
}

test('diagram text cannot fetch resources or execute script', async t => {
  const page = await pageFor(t, `flowchart LR\n A["<img src='https://example.invalid/pixel' onerror='alert(1)'>"] --> B[Done]`);
  await page.locator('#export').click(); await page.locator('#svg').click();
  const svg = await page.evaluate(() => atob(window.messages.find(m => m.action === 'save').data));
  assert.doesNotMatch(svg, /<image|<a\b|\sonerror=/);
  assert.equal(await page.locator('#picture').isVisible(), true);
});

test('copies the image with a button, shortcuts and the context menu', async t => {
  const page = await pageFor(t, 'flowchart LR\n A[Copy me] --> B[Done]');
  await page.locator('#export').click(); await page.locator('#copy-image').click();
  await page.keyboard.press('Meta+c');
  await page.keyboard.press('Control+c');
  await page.locator('#picture').click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Copy image', exact: true }).click();
  const copies = await page.evaluate(() => messages.filter(m => m.action === 'copy-image'));
  assert.equal(copies.length, 4);

  for (const copy of copies) {
    assert.equal(copy.mime, 'image/png');
    assert.equal(Buffer.from(copy.data, 'base64').subarray(1, 4).toString(), 'PNG');
  }

  await page.locator('#picture').click({ button: 'right' });
  await page.keyboard.press('ArrowDown');
  assert.equal(await page.getByRole('menuitem', { name: 'Save image', exact: true }).evaluate(el => el === document.activeElement), true);
  await page.keyboard.press('Enter');
  assert.ok(await page.evaluate(() => messages.some(m => m.action === 'save' && m.mime === 'image/png')));
  await page.locator('#picture').click({ button: 'right' });
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('#menu').isHidden(), true);
  await page.locator('#source').click();
  await page.evaluate(() => {
    const range = document.createRange(); range.selectNodeContents(document.getElementById('code'));
    getSelection().removeAllRanges(); getSelection().addRange(range);
  });
  await page.keyboard.press('Meta+c');
  assert.equal(await page.evaluate(() => messages.filter(m => m.action === 'copy-image').length), 4);
});

test('double-click toggles zoom in expanded view', async t => {
  const source = 'flowchart LR\n A[Start] --> B[End]';
  const page = await pageFor(t, source, true);
  await page.locator('#picture').waitFor({ state: 'visible', timeout: 10000 });
  const fitted = await page.locator('#picture').evaluate(img => img.clientWidth);
  await page.locator('#stage').dblclick();
  const zoomed = await page.locator('#picture').evaluate(img => img.clientWidth);
  assert.ok(zoomed > fitted, `expected ${zoomed} > ${fitted}`);
  await page.locator('#stage').dblclick();
  const reset = await page.locator('#picture').evaluate(img => img.clientWidth);
  assert.ok(Math.abs(reset - fitted) <= 2, `expected ${reset} ~= ${fitted}`);
});

test('renders inline SVG drawing, keeps internal refs, strips unsafe nodes, and exports', async t => {
  const source = `<svg viewBox="0 0 320 180">
    <title>Motor schematic</title>
    <defs>
      <linearGradient id="g1"><stop offset="0%" stop-color="#3b9b7a"/><stop offset="100%" stop-color="#5e6ad2"/></linearGradient>
      <rect id="cell" width="40" height="24" rx="4"/>
    </defs>
    <script>alert(1)</script>
    <rect x="10" y="20" width="120" height="80" fill="url(#g1)" onclick="alert(2)"/>
    <use href="#cell" x="150" y="40"/>
    <use href="https://evil.example/a.svg#x" x="200" y="40"/>
    <a href="javascript:alert(3)"><text x="20" y="60">Bad</text></a>
    <text x="20" y="140" fill="currentColor">Battery to Motor</text>
  </svg>`;
  const page = await pageFor(t, source, true, { format: 'svg' });
  await page.locator('#picture').waitFor({ state: 'visible', timeout: 10000 });
  assert.equal(await page.locator('#kind').textContent(), 'Motor schematic');
  await page.locator('#export').click();
  await page.locator('#svg').click();
  const saved = await page.evaluate(() => window.messages.find(m => m.action === 'save'));
  assert.equal(saved.name, 'drawing.svg');
  const out = Buffer.from(saved.data, 'base64').toString();
  assert.match(out, /url\(#g1\)/);
  assert.match(out, /href="#cell"/);
  assert.doesNotMatch(out, /<script|onclick|evil\.example|<a\b|javascript:/);
});

test('inline SVG synthesizes viewBox from width and height and rejects broken XML', async t => {
  const sized = '<svg width="240" height="120"><circle cx="120" cy="60" r="40" fill="#5e6ad2"/></svg>';
  const page = await pageFor(t, sized, false, { format: 'svg' });
  await page.locator('#picture').waitFor({ state: 'visible', timeout: 10000 });
  assert.equal(await page.locator('#kind').textContent(), 'Drawing');

  const broken = await pageFor(t, '<svg><unclosed></svg>', false, { format: 'svg' });
  assert.equal(await broken.locator('#code').isVisible(), true);
  assert.equal(await broken.locator('#svg').isDisabled(), true);
});

test('renders interactive 3D scene with controls, animation toggle, and PNG export', async t => {
  const spec = JSON.stringify({
    title: 'Electric motor and propeller',
    objects: [
      { type: 'box', position: [-2, 0.5, 0], size: [1.2, 0.9, 0.8], color: '#3b9b7a', label: 'Battery' },
      { type: 'cylinder', position: [0.5, 0.5, 0], rotation: [0, 0, 90], radius: 0.45, height: 1.1, color: '#8fb3e8', label: 'Motor' },
      { type: 'tube', points: [[-1.4, 0.6, 0.2], [-0.5, 0.8, 0.2], [0, 0.6, 0.2]], radius: 0.04, color: '#f07a6a' },
      { type: 'arrow', from: [1.3, 0.5, 0], to: [2.5, 0.5, 0], color: '#e8c46a', label: 'Thrust' },
      { type: 'group', position: [1.15, 0.5, 0], spin: [180, 0, 0], children: [
        { type: 'box', size: [0.08, 1.4, 0.18], color: '#e3e4e6' },
      ] },
    ],
  });
  const page = await scenePageFor(t, spec, true);
  await page.waitForFunction(() => window.messages.some(m => m.action === 'rendered' || m.action === 'error'), { timeout: 10000 });
  const result = await page.evaluate(() => window.messages.find(m => m.action === 'rendered' || m.action === 'error'));
  assert.equal(result.action, 'rendered');
  assert.equal(await page.locator('#kind').textContent(), 'Electric motor and propeller');
  assert.equal(await page.locator('#labels .label').count(), 3);
  assert.equal(await page.locator('#play').isVisible(), true);
  await page.locator('#wireframe').click();
  assert.equal(await page.locator('#wireframe').getAttribute('aria-pressed'), 'true');
  await page.locator('#play').click();
  assert.equal(await page.locator('#play').getAttribute('aria-pressed'), 'false');
  await page.locator('#reset').click();
  await page.locator('#stage').dblclick();
  await page.locator('#export').click();
  await page.locator('#png').click();
  const saved = await page.evaluate(() => window.messages.find(m => m.action === 'save'));
  assert.equal(saved.name, 'scene-3d.png');
  assert.equal(Buffer.from(saved.data, 'base64').subarray(1, 4).toString(), 'PNG');
  await page.locator('#source').click();
  assert.equal(await page.locator('#code').isVisible(), true);
});

test('3D scene labels scale down in crowded or distant views and avoid overlapping', async t => {
  const crowded = JSON.stringify({
    title: 'Crowded pipeline',
    objects: [
      { type: 'box', position: [-2.4, 0.4, 0], size: [0.8, 0.8, 0.8], color: '#5b8fd9', label: 'Block A' },
      { type: 'box', position: [-1.5, 0.4, 0], size: [0.8, 0.8, 0.8], color: '#5b8fd9', label: 'Block B' },
      { type: 'box', position: [-0.6, 0.4, 0], size: [0.8, 0.8, 0.8], color: '#5b8fd9', label: 'Block C' },
      { type: 'arrow', from: [-1.6, 0.1, 0.5], to: [0.2, 0.1, 0.5], color: '#b58b4c', label: 'Back-reference match' },
      { type: 'box', position: [0.8, 0.5, 0], size: [1.1, 1.0, 1.0], color: '#3b9b7a', label: 'Tokens + match' },
      { type: 'sphere', position: [0.8, 0.1, 0.8], radius: 0.2, color: '#c99a49', label: 'Repeated data' },
      { type: 'box', position: [2.6, 0.5, 0], size: [1.2, 1.0, 1.0], color: '#9c6ade', label: 'Entropy encoded bitstream output with long description' },
    ],
  });
  const sparse = JSON.stringify({
    title: 'Sparse scene',
    objects: [
      { type: 'box', position: [-2, 0.5, 0], size: [1.2, 0.9, 0.8], color: '#3b9b7a', label: 'Battery' },
      { type: 'cylinder', position: [1, 0.5, 0], radius: 0.5, height: 1.1, color: '#8fb3e8', label: 'Motor' },
    ],
  });
  const distant = JSON.stringify({
    ...JSON.parse(crowded),
    camera: { position: [8, 7, 15], target: [0, 0.4, 0] },
  });

  const measure = async (spec, viewport, expanded = false) => {
    const page = await browser.newPage({ viewport });
    t.after(() => page.close());
    await page.addInitScript(() => { window.messages = []; window.thingyDiagram = { postMessage: text => window.messages.push(JSON.parse(text)) }; });
    await page.goto(new URL('../assets/scene3d.html', import.meta.url).href);
    await page.evaluate(input => window.renderScene3D(input), { source: spec, expanded });
    await page.waitForFunction(() => window.messages.some(m => m.action === 'rendered'), { timeout: 10000 });
    return page.evaluate(() => {
      const stage = document.getElementById('stage').getBoundingClientRect();
      return [...document.querySelectorAll('#labels .label')].map(el => {
        const r = el.getBoundingClientRect();
        return {
          text: el.textContent,
          fontSize: parseFloat(getComputedStyle(el).fontSize),
          left: r.left - stage.left,
          top: r.top - stage.top,
          right: r.right - stage.left,
          bottom: r.bottom - stage.top,
          width: r.width,
          stageWidth: stage.width,
          stageHeight: stage.height,
        };
      });
    });
  };

  const inlineCrowded = await measure(crowded, { width: 660, height: 400 }, false);
  const inlineDistant = await measure(distant, { width: 660, height: 400 }, false);
  const inlineSparse = await measure(sparse, { width: 660, height: 400 }, false);
  const expandedCrowded = await measure(crowded, { width: 1000, height: 650 }, true);

  assert.equal(inlineCrowded.length, 7);
  assert.ok(inlineCrowded[0].fontSize < inlineSparse[0].fontSize, `expected crowded ${inlineCrowded[0].fontSize} < sparse ${inlineSparse[0].fontSize}`);
  assert.ok(inlineDistant[0].fontSize <= inlineCrowded[0].fontSize, `expected distant ${inlineDistant[0].fontSize} <= inline ${inlineCrowded[0].fontSize}`);
  assert.ok(inlineCrowded[0].fontSize < expandedCrowded[0].fontSize, `expected inline ${inlineCrowded[0].fontSize} < expanded ${expandedCrowded[0].fontSize}`);

  for (const labels of [inlineCrowded, inlineDistant]) {
    for (let i = 0; i < labels.length; i++) {
      const a = labels[i];
      assert.ok(a.left >= 0 && a.top >= 0 && a.right <= a.stageWidth + 1 && a.bottom <= a.stageHeight + 1, `label out of bounds: ${JSON.stringify(a)}`);
      assert.ok(a.width <= 172, `expected clamped label width, got ${a.width} for ${a.text}`);
      for (let j = i + 1; j < labels.length; j++) {
        const b = labels[j];
        const overlaps = a.left < b.right - 1 && a.right > b.left + 1 && a.top < b.bottom - 1 && a.bottom > b.top + 1;
        assert.equal(overlaps, false, `labels overlap: ${a.text} vs ${b.text}`);
      }
    }
  }
});

test('invalid 3D scene falls back to source', async t => {
  for (const bad of ['{not json', '{}', JSON.stringify({ objects: [] })]) {
    const page = await scenePageFor(t, bad);
    await page.waitForFunction(() => window.messages.some(m => m.action === 'error'), { timeout: 10000 });
    assert.equal(await page.locator('#code').isVisible(), true);
    assert.equal(await page.locator('#export').isDisabled(), true);
  }
});

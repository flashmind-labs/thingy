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

async function movingScene(t, spec, reducedMotion = 'no-preference') {
  const page = await browser.newPage({ reducedMotion });
  t.after(() => page.close());
  await page.addInitScript(() => { window.messages = []; window.thingyDiagram = { postMessage: text => window.messages.push(JSON.parse(text)) }; });
  await page.goto(new URL('../assets/scene3d.html', import.meta.url).href);
  await page.evaluate(source => window.renderScene3D({ source, expanded: true }), JSON.stringify(spec));
  assert.ok(await page.evaluate(() => window.messages.some(m => m.action === 'rendered')));
  return page;
}
const labelAt = (page, text) => page.locator('#labels .label', { hasText: text }).evaluate(el =>
  ({ x: parseFloat(el.style.left), y: parseFloat(el.style.top), hidden: el.hidden }));

test('3D keyframes move, fade and scale parts, then stop and replay', async t => {
  const page = await movingScene(t, {
    loop: false,
    objects: [
      { type: 'box', label: 'Lift', keys: [{ t: 0, position: [0, 0, 0] }, { t: 0.6, position: [0, 4, 0] }] },
      { type: 'group', position: [3, 0, 0], keys: [{ t: 0, opacity: 1 }, { t: 0.5, opacity: 0 }], children: [{ type: 'sphere', label: 'Ghost' }] },
      { type: 'box', label: 'Grown', position: [-3, 0, 0], keys: [{ t: 0, scale: 0 }, { t: 0.5, scale: 1 }] },
    ],
  });
  const play = page.locator('#play');
  await play.getByText('Play', { exact: true }).waitFor();
  const end = await labelAt(page, 'Lift');
  assert.equal((await labelAt(page, 'Ghost')).hidden, true);
  assert.equal((await labelAt(page, 'Grown')).hidden, false);
  const box = await page.locator('#stage').boundingBox();
  assert.ok(end.y > 10 && end.y < box.height / 2, 'the end position is framed');

  await play.click();
  await page.waitForFunction(y => parseFloat(document.querySelector('#labels .label').style.top) > y + 20, end.y);
  await play.getByText('Play', { exact: true }).waitFor();
  assert.equal((await labelAt(page, 'Lift')).y, end.y);
});

test('a 3D path loops, and reduced motion shows the finished scene', async t => {
  const objects = [
    { type: 'sphere' },
    { type: 'box', size: 0.3, label: 'Moon', path: { points: [[2, 0, 0], [0, 0, 2], [-2, 0, 0], [0, 0, -2]], closed: true, duration: 1, align: true } },
  ];
  const page = await movingScene(t, { objects });
  const start = await labelAt(page, 'Moon');
  await page.waitForFunction(x => Math.abs(parseFloat(document.querySelector('#labels .label').style.left) - x) > 40, start.x);
  await page.waitForTimeout(1300);
  assert.equal(await page.locator('#play').textContent(), 'Pause');

  const still = await movingScene(t, { objects: [{ type: 'box', label: 'Built', keys: [{ t: 0, opacity: 0 }, { t: 1, opacity: 1 }] }] }, 'reduce');
  await still.waitForFunction(() => document.querySelector('#labels .label').style.opacity === '1');
  assert.equal(await still.locator('#play').textContent(), 'Play');
});

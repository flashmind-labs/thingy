import { test } from "node:test";
import assert from "node:assert/strict";
import { chromium, webkit } from "playwright";
import { hostedPage, sharedBrowser } from "./glb.mjs";

const browser = sharedBrowser({ chromium, webkit });
async function pageFor(t, source, expanded = false, extra = {}) {
  const page = await hostedPage(browser(), t, "index.html");
  await page.evaluate(input => window.renderDiagram(input), { source, expanded, ...extra });
  return page;
}
async function scenePageFor(t, source, expanded = false) {
  const page = await hostedPage(browser(), t, "scene3d.html");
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
  await page.locator('#export').click(); await page.locator('#source').click();
  assert.equal(await page.locator('#code').textContent(), source);
  await page.locator('#export').click(); await page.locator('#copy').click();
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
    <text x="20" y="140" fill="var(--red, #123456)">Battery to Motor</text>
    <text x="20" y="160" fill="var(--other, #123456)">Unknown color</text>
  </svg>`;
  const hues = { red: '#aa0001', yellow: '#aa0002', green: '#aa0003', blue: '#aa0004' };
  const page = await pageFor(t, source, true, { format: 'svg', hues });
  await page.locator('#picture').waitFor({ state: 'visible', timeout: 10000 });
  assert.equal(await page.locator('#kind').textContent(), 'Motor schematic');
  await page.locator('#export').click();
  await page.locator('#svg').click();
  const saved = await page.evaluate(() => window.messages.find(m => m.action === 'save'));
  assert.equal(saved.name, 'drawing.svg');
  const out = Buffer.from(saved.data, 'base64').toString();
  assert.match(out, /url\(#g1\)/);
  assert.match(out, /href="#cell"/);
  assert.match(out, /fill="#aa0001"/);
  assert.match(out, /var\(--other, #123456\)/);
  assert.doesNotMatch(out, /<script|onclick|evil\.example|<a\b|javascript:/);
});

// WebKit is the Mac app's engine. It draws nothing outside the SVG namespace, which Chromium hides.
test('a drawing that leaves out its namespace keeps its shapes in WebKit', async t => {
  const mac = await webkit.launch();
  t.after(() => mac.close());
  const page = await hostedPage(mac, t, 'index.html');
  await page.evaluate(input => window.renderDiagram(input), { source: '<svg viewBox="0 0 10 10"><rect width="5" height="5"/></svg>', format: 'svg' });
  await page.locator('#export').click(); await page.locator('#svg').click();
  const saved = await page.evaluate(() => atob(window.messages.find(m => m.action === 'save').data));
  assert.doesNotMatch(saved, /xmlns=""/);
});

test('a drawing loses its own panel only where its labels still show', async t => {
  const source = '<svg viewBox="0 0 350 220"><title>Lens</title><rect width="350" height="220" rx="13" fill="#111827"/><text x="20" y="40" fill="#e5e7eb">Lens</text></svg>';

  for (const [dark, kept] of [[true, false], [false, true]]) {
    const page = await pageFor(t, source, false, { format: 'svg', dark });
    await page.locator('#export').click(); await page.locator('#svg').click();
    const saved = await page.evaluate(() => atob(window.messages.find(m => m.action === 'save').data));
    assert.equal(saved.includes('<rect'), kept);
  }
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
  await page.locator('#export').click(); await page.locator('#source').click();
  assert.equal(await page.locator('#code').isVisible(), true);
});

async function movingScene(t, spec, reducedMotion = 'no-preference') {
  const page = await hostedPage(browser(), t, 'scene3d.html', { reducedMotion });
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

test('3D parts cast a shadow that follows them, and metal reflects its surroundings', async t => {
  /// The darkest and brightest gray in the middle of a drawn scene.
  const tones = async objects => {
    const page = await movingScene(t, { background: '#ffffff', camera: { position: [0, 9, 0.01], target: [0, 0, 0] }, loop: false, objects });
    await page.waitForFunction(() => document.getElementById('play').textContent !== 'Pause' || document.getElementById('play').hidden);
    await page.locator('#export').click();
    await page.locator('#png').click();
    return page.evaluate(async () => {
      const image = new Image();
      image.src = `data:image/png;base64,${window.messages.find(m => m.action === 'save').data}`;
      await image.decode();
      const canvas = document.createElement('canvas');
      canvas.width = image.width; canvas.height = image.height;
      const context = canvas.getContext('2d');
      context.drawImage(image, 0, 0);
      const size = Math.round(image.height / 6);
      const { data } = context.getImageData((image.width - size) / 2, (image.height - size) / 2, size, size);
      let low = 255, high = 0;
      for (let i = 0; i < data.length; i += 4) { low = Math.min(low, data[i]); high = Math.max(high, data[i]); }
      return { low, high };
    });
  };
  const floor = { type: 'box', position: [0, -0.1, 0], size: [8, 0.2, 8], color: '#808080' };
  // The key light comes from +x, +z, so a part up there shades the middle.
  const blocker = opacity => ({ type: 'box', position: [1.65, 2.4, 1.8], size: [0.9, 0.2, 0.9], opacity });
  const clear = await tones([floor, blocker(0.2)]), shaded = await tones([floor, blocker(1)]);
  assert.ok(shaded.low < clear.low - 15, `shaded ${shaded.low}, clear ${clear.low}`);

  const arriving = { ...blocker(1), position: [-3, 2.4, -3], keys: [{ t: 0, position: [-3, 2.4, -3] }, { t: 0.4, position: blocker(1).position }] };
  const arrived = await tones([floor, arriving]);
  assert.ok(Math.abs(arrived.low - shaded.low) < 8, `arrived ${arrived.low}, shaded ${shaded.low}`);

  const chrome = await tones([{ type: 'sphere', radius: 3, color: '#ffffff', metalness: 1, roughness: 0.1 }]);
  assert.ok(chrome.high - chrome.low > 40, `chrome from ${chrome.low} to ${chrome.high}`);
});

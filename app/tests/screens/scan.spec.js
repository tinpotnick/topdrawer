// Scanning a document (SPEC.md §19.1): the page is found in the picture,
// pulled square and cleaned, one page or several. And files on an item
// that is still being written.
import { test, expect, signIn, PHONE } from './helpers.js';

test.use({ viewport: PHONE });

/// Where the made-up page sits in the made-up photo, clockwise from the
/// top left: tilted, and seen from one side.
const PAGE = [[300, 150], [1300, 250], [1200, 1050], [250, 950]];
const SIZE = [1600, 1200];

/// A photo of a white page on a dark table, with a red mark in the page's
/// top left corner and some lines of writing. `page` false gives the
/// table alone.
const photo = async (page, withPage = true) => Buffer.from(await page.evaluate(async ([corners, [w, h], withPage]) => {
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = '#3a3530';
  ctx.fillRect(0, 0, w, h);
  if (withPage) {
    ctx.fillStyle = '#e6e2da';
    ctx.beginPath();
    corners.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
    ctx.closePath();
    ctx.fill();
    ctx.fillStyle = '#c00000';
    ctx.fillRect(360, 230, 120, 90);
    ctx.fillStyle = '#222';
    for (let line = 0; line < 8; line++) ctx.fillRect(420, 420 + line * 60, 640, 14);
  }
  const blob = await new Promise((r) => canvas.toBlob(r, 'image/png'));
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let text = '';
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(text);
}, [PAGE, SIZE, withPage]), 'base64');

/// There is no camera here, so the picture is chosen instead.
const give = async (page, buffer) => {
  await expect(page.locator('.camera')).toContainText('The camera cannot be used here');
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('text=Use a picture from this device')]);
  await chooser.setFiles({ name: 'photo.png', mimeType: 'image/png', buffer });
  await page.waitForSelector('.crop');
};

/// Where the four corners have been put, as shares of the picture.
const corners = (page) => page.locator('.corner').evaluateAll((all) => all.map((c) => [parseFloat(c.style.left) / 100, parseFloat(c.style.top) / 100]));

/// The colour at a place in the picture being shown, as shares of it.
const colourAt = (page, x, y) => page.locator('img.attached').evaluate(async (img, [x, y]) => {
  await img.decode();
  const canvas = document.createElement('canvas');
  canvas.width = img.naturalWidth;
  canvas.height = img.naturalHeight;
  const ctx = canvas.getContext('2d');
  ctx.drawImage(img, 0, 0);
  return [...ctx.getImageData(Math.round(x * canvas.width), Math.round(y * canvas.height), 1, 1).data.slice(0, 3)];
}, [x, y]);

test('a page is found in a photo, pulled square, cleaned and attached', async ({ page, device }) => {
  const mine = await device();
  const space = await mine.setUp('Bob', 'Phone');
  const item = await mine.add(space, 'note', { title: 'Passport' });
  await signIn(page, mine, 'Bob', 'Phone');
  await page.click('.row:has(.title:text-is("Passport"))');

  await page.click('text=Use the camera');
  await give(page, await photo(page));
  await expect(page.locator('.sheet')).toContainText('A page was found');
  const found = await corners(page);
  PAGE.forEach(([x, y], i) => {
    expect(Math.abs(found[i][0] - x / SIZE[0])).toBeLessThan(0.02);
    expect(Math.abs(found[i][1] - y / SIZE[1])).toBeLessThan(0.02);
  });
  // What it will look like is shown before anything is attached.
  expect(await page.locator('.crop-result').evaluate((c) => c.width)).toBeGreaterThan(100);

  // It says it is working before the work starts, and cannot be pressed twice.
  await page.evaluate(() => {
    window.saidWorking = false;
    new MutationObserver(() => {
      const line = document.querySelector('.sheet .working');
      if (line?.textContent === 'Working on the picture.' && document.querySelector('.sheet .btn.primary')?.disabled) window.saidWorking = true;
    }).observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
  });
  await page.click('text=Attach this picture');
  await expect(page.locator('.files .row .title')).toHaveText([/^scan-.*\.jpg$/]);
  expect(await page.evaluate(() => window.saidWorking)).toBe(true);
  const kept = (await mine.call('item', { space, item })).files[0];
  expect(kept.picture).toBe(true);

  // The scan is the page and nothing else: about as wide and tall as the
  // page was, white to its edges, the red mark still top left, ink dark.
  await page.click('button[aria-label^="Open scan-"]');
  const [w, h] = await page.locator('img.attached').evaluate(async (img) => { await img.decode(); return [img.naturalWidth, img.naturalHeight]; });
  expect(w / h).toBeGreaterThan(1.15);
  expect(w / h).toBeLessThan(1.35);
  for (const [x, y] of [[0.02, 0.03], [0.98, 0.03], [0.98, 0.97], [0.02, 0.97], [0.5, 0.15]]) {
    for (const part of await colourAt(page, x, y)) expect(part).toBeGreaterThan(235);
  }
  const [r, g, b] = await colourAt(page, 0.16, 0.16);
  expect(r).toBeGreaterThan(150);
  expect(g).toBeLessThan(80);
  expect(b).toBeLessThan(80);
  for (const part of await colourAt(page, 0.5, 0.345)) expect(part).toBeLessThan(90);
});

test('several are taken in one go, and where no page is found it starts as a plain photo', async ({ page, device }) => {
  const mine = await device();
  const space = await mine.setUp('Bob', 'Phone');
  await mine.add(space, 'note', { title: 'Tenancy' });
  await signIn(page, mine, 'Bob', 'Phone');
  await page.click('.row:has(.title:text-is("Tenancy"))');

  await page.click('text=Use the camera');
  await give(page, await photo(page));
  await page.click('button:has-text("Add another")');

  // The second picture has no page to find: the corners start at the
  // picture's own, and can be moved with the keyboard as well as dragged.
  await expect(page.locator('.camera h2')).toHaveText('Picture 2');
  await give(page, await photo(page, false));
  await expect(page.locator('.sheet')).toContainText('No page was found');
  expect(await corners(page)).toEqual([[0, 0], [1, 0], [1, 1], [0, 1]]);
  await expect(page.locator('select[aria-label="How it should look"]')).toHaveValue('colour');
  await page.focus('button[aria-label="Top left corner"]');
  await page.keyboard.press('Shift+ArrowRight');
  await page.keyboard.press('Shift+ArrowDown');
  const moved = (await corners(page))[0];
  expect(moved[0]).toBeGreaterThan(0.04);
  expect(moved[1]).toBeGreaterThan(0.04);
  await page.selectOption('select[aria-label="How it should look"]', 'grey');

  await page.click('text=Attach 2 pictures');
  await expect(page.locator('.files .row .title')).toHaveText([/^scan-.*-1\.jpg$/, /^scan-.*-2\.jpg$/]);
});

test('a new item takes files before it is saved', async ({ page, device }) => {
  const mine = await device();
  const space = await mine.setUp('Bob', 'Phone');
  await signIn(page, mine, 'Bob', 'Phone');
  await page.click('.fab');
  await page.click('.sheet .row:has-text("Note")');
  await page.waitForSelector('form.edit');
  await page.fill('form.edit [aria-label="Title"]', 'Boiler');

  // Every way of adding a file is offered while the item is being written.
  await expect(page.locator('form.edit .files .pair button')).toHaveText(['Use the camera', 'Attach a file']);
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('text=Attach a file')]);
  await chooser.setFiles({ name: 'manual.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4 made up') });
  const [again] = await Promise.all([page.waitForEvent('filechooser'), page.click('text=Attach a file')]);
  await again.setFiles({ name: 'not wanted.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4 other') });
  await expect(page.locator('form.edit .files .row .sub')).toHaveText([/Attached when you save/, /Attached when you save/]);
  await page.click('button[aria-label="Remove not wanted.pdf"]');
  // What was typed is still there.
  await expect(page.locator('form.edit [aria-label="Title"]')).toHaveValue('Boiler');

  await page.click('.dock button');
  await expect(page.locator('h1').first()).toHaveText('Boiler');
  await expect(page.locator('.files .row .title')).toHaveText(['manual.pdf']);
  const items = (await mine.call('overview')).spaces.find((s) => s.id === space);
  expect(items).toBeTruthy();
});

test('the page is outlined in what the camera sees, before the picture is taken', async ({ page, device }) => {
  const mine = await device();
  const space = await mine.setUp('Bob', 'Phone');
  await mine.add(space, 'note', { title: 'Passport' });
  // A camera that sees the made-up page on its table.
  await page.addInitScript(([corners, [w, h]]) => {
    // A phone with two back cameras: asked for "the back camera" it hands
    // over the wide one, which has no light. The main one has.
    window.opened = [];
    navigator.mediaDevices.enumerateDevices = async () => [
      { kind: 'videoinput', label: 'camera 2, facing back', deviceId: 'wide' },
      { kind: 'videoinput', label: 'camera 1, facing front', deviceId: 'front' },
      { kind: 'videoinput', label: 'camera 0, facing back', deviceId: 'main' },
    ];
    navigator.mediaDevices.getUserMedia = async (asked) => {
      const which = asked.video.deviceId?.exact || 'wide';
      window.opened.push(which);
      const light = which === 'main';
      const canvas = document.createElement('canvas');
      canvas.width = w;
      canvas.height = h;
      const ctx = canvas.getContext('2d');
      const paint = () => {
        ctx.fillStyle = '#3a3530';
        ctx.fillRect(0, 0, w, h);
        ctx.fillStyle = '#e6e2da';
        ctx.beginPath();
        corners.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
        ctx.closePath();
        ctx.fill();
      };
      paint();
      setInterval(paint, 100);
      const stream = canvas.captureStream(10);
      const track = stream.getVideoTracks()[0];
      track.getSettings = () => ({ deviceId: which });
      if (light) {
        window.lightWas = [];
        track.getCapabilities = () => ({ torch: true });
        track.applyConstraints = async (c) => { window.lightWas.push(c.advanced[0].torch); };
      }
      return stream;
    };
  }, [PAGE, SIZE]);
  await signIn(page, mine, 'Bob', 'Phone');
  await page.click('.row:has(.title:text-is("Passport"))');
  await page.click('text=Use the camera');

  await expect(page.locator('.camera-status')).toHaveText('Page found');

  // The camera with the light was found and is the one in use.
  expect(await page.evaluate(() => window.opened)).toEqual(['wide', 'main']);
  // The light starts off, and is switched from here.
  await page.click('button[aria-label="Turn the light on"]');
  await expect(page.locator('.camera-side.on')).toHaveText('Light');
  await page.click('button[aria-label="Turn the light off"]');
  await expect(page.locator('button[aria-label="Turn the light on"]')).toBeVisible();

  // Laid out as a camera: the button that takes the picture is on screen
  // without scrolling, below what the camera sees.
  const [shutter, seen, screen] = [await page.locator('.shutter').boundingBox(), await page.locator('video.live').boundingBox(), page.viewportSize()];
  expect(shutter.y + shutter.height).toBeLessThanOrEqual(screen.height);
  expect(seen.y + seen.height).toBeLessThanOrEqual(shutter.y);
  expect(seen.height).toBeGreaterThan(screen.height * 0.3);
  expect(await page.evaluate(() => document.querySelector('.camera').scrollHeight <= window.innerHeight)).toBe(true);
  expect(await page.evaluate(() => window.lightWas)).toEqual([true, false]);
  const points = (await page.locator('.live-frame polygon').getAttribute('points')).split(' ').map((p) => p.split(',').map(Number));
  PAGE.forEach(([x, y], i) => {
    expect(Math.abs(points[i][0] - (x / SIZE[0]) * 100)).toBeLessThan(2);
    expect(Math.abs(points[i][1] - (y / SIZE[1]) * 100)).toBeLessThan(2);
  });

  // The picture taken is the one that was outlined.
  await page.click('button[aria-label="Take the picture"]');
  await page.waitForSelector('.crop');
  // Next time it goes straight to the camera it settled on.
  await page.click('button:has-text("Take it again")');
  await expect(page.locator('.camera-status')).toHaveText('Page found');
  expect(await page.evaluate(() => window.opened)).toEqual(['wide', 'main', 'main']);
  await page.click('button[aria-label="Take the picture"]');
  await page.waitForSelector('.crop');
  const found = await corners(page);
  PAGE.forEach(([x, y], i) => {
    expect(Math.abs(found[i][0] - x / SIZE[0])).toBeLessThan(0.02);
    expect(Math.abs(found[i][1] - y / SIZE[1])).toBeLessThan(0.02);
  });
});

test('a picture with no page in it is attached as a photo, in one press', async ({ page, device }) => {
  const mine = await device();
  const space = await mine.setUp('Bob', 'Phone');
  await mine.add(space, 'note', { title: 'Boiler' });
  await signIn(page, mine, 'Bob', 'Phone');
  await page.click('.row:has(.title:text-is("Boiler"))');
  await page.click('text=Use the camera');
  await give(page, await photo(page, false));
  await page.click('text=Attach this picture');
  await expect(page.locator('.files .row .title')).toHaveText([/^photo-.*\.jpg$/]);
  // Left as it was: the dark table is still dark, and all of it is there.
  await page.click('button[aria-label^="Open photo-"]');
  const [w, h] = await page.locator('img.attached').evaluate(async (img) => { await img.decode(); return [img.naturalWidth, img.naturalHeight]; });
  expect(Math.abs(w / h - SIZE[0] / SIZE[1])).toBeLessThan(0.01);
  for (const part of await colourAt(page, 0.5, 0.5)) expect(part).toBeLessThan(90);
});

test('a camera with no light of its own offers none', async ({ page, device }) => {
  const mine = await device();
  const space = await mine.setUp('Bob', 'Phone');
  await mine.add(space, 'note', { title: 'Passport' });
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      const canvas = document.createElement('canvas');
      canvas.width = 640;
      canvas.height = 480;
      const ctx = canvas.getContext('2d');
      setInterval(() => { ctx.fillStyle = '#3a3530'; ctx.fillRect(0, 0, 640, 480); }, 100);
      return canvas.captureStream(10);
    };
  });
  await signIn(page, mine, 'Bob', 'Phone');
  await page.click('.row:has(.title:text-is("Passport"))');
  await page.click('text=Use the camera');
  await expect(page.locator('button[aria-label="Take the picture"]')).toBeEnabled();
  await page.waitForTimeout(1000);
  await expect(page.locator('button[aria-label^="Turn the light"]')).toBeHidden();
});

// Files attached to an item (SPEC.md §19): attaching, a large picture made
// smaller, showing a picture inside the app, handing a document to another
// app, and the file reaching another device.
import { test, expect, signIn, pair, fakeDesktop, PHONE } from './helpers.js';

test.use({ viewport: PHONE });

/// A wide picture with a patch of noise in it: noise does not compress,
/// so the file is large. Given as base64.
const noisyPng = (page, side) => page.evaluate(async (side) => {
  const canvas = document.createElement('canvas');
  canvas.width = side;
  canvas.height = side / 2;
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  const image = ctx.createImageData(700, 700);
  for (let i = 0; i < image.data.length; i++) image.data[i] = i % 4 === 3 ? 255 : Math.floor(Math.random() * 256);
  ctx.putImageData(image, 0, 0);
  const blob = await new Promise((r) => canvas.toBlob(r, 'image/png'));
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let text = '';
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(text);
}, side);

const attach = async (page, file) => {
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('text=Attach a file')]);
  await chooser.setFiles(file);
};

test('a picture and a document are attached, shown, sent and removed', async ({ page, device }) => {
  const [mine, hers] = [await device(), await device()];
  const space = await mine.setUp('Bob', 'Phone');
  await hers.setUp('Bobbette', 'Phone');
  await pair(mine, hers, space);
  const item = await mine.add(space, 'note', { title: 'Passport' });
  await fakeDesktop(page);
  await signIn(page, mine, 'Bob', 'Phone');
  await page.click('.row:has(.title:text-is("Passport"))');
  await expect(page.locator('.files h2')).toHaveText('Files');
  await expect(page.locator('.files .row')).toHaveCount(0);

  // A large picture is made smaller on the way in.
  const big = Buffer.from(await noisyPng(page, 3000), 'base64');
  expect(big.length).toBeGreaterThan(1024 * 1024);
  await attach(page, { name: 'passport scan.png', mimeType: 'image/png', buffer: big });
  await expect(page.locator('#toast')).toContainText('made smaller');
  await expect(page.locator('.files .row .title')).toHaveText(['passport scan.jpg']);
  const kept = (await mine.call('item', { space, item })).files[0];
  expect(kept.size).toBeLessThan(big.length);
  expect(kept.picture).toBe(true);

  // A document is attached as it is.
  await attach(page, { name: 'policy.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4 made up') });
  await expect(page.locator('.files .row .title')).toHaveText(['passport scan.jpg', 'policy.pdf']);
  await expect(page.locator('.files p.small')).toContainText('opened by another app');

  // The picture is shown here; the document goes to another app by name.
  await page.click('button[aria-label="Open passport scan.jpg"]');
  await expect(page.locator('.sheet img.attached')).toBeVisible();
  const shown = await page.locator('.sheet img.attached').evaluate((img) => img.decode().then(() => Math.max(img.naturalWidth, img.naturalHeight)));
  expect(shown).toBe(2400);
  await page.click('.sheet .btn:has-text("Close")');
  await page.click('button[aria-label="Open policy.pdf"]');
  await expect.poll(() => page.evaluate(() => window.__fake.calls.includes('open_attached'))).toBe(true);

  // Too large is refused in plain words.
  await attach(page, { name: 'film.mp4', mimeType: 'video/mp4', buffer: Buffer.alloc(10 * 1024 * 1024 + 1) });
  await expect(page.locator('.sheet h2')).toHaveText('That could not be attached');
  await expect(page.locator('.sheet')).toContainText('10 MB');
  await page.click('.sheet .btn:has-text("Close")');

  // The other device gets both with the next file.
  const got = await hers.open(await mine.send(space));
  expect(got.files).toBe(2);
  expect((await hers.call('item', { space, item })).files.map((f) => [f.name, f.here])).toEqual([['passport scan.jpg', true], ['policy.pdf', true]]);

  // Removing asks first.
  await page.click('button[aria-label="Remove policy.pdf"]');
  await page.click('.sheet .btn.danger');
  await expect(page.locator('.files .row .title')).toHaveText(['passport scan.jpg']);
});

test('a file that has not arrived yet says so', async ({ page, device }) => {
  const [mine, tablet] = [await device(), await device()];
  const space = await mine.setUp('Bob', 'Phone');
  const item = await mine.add(space, 'note', { title: 'Passport' });
  await mine.call('attach', { space, item, name: 'passport.jpg', mime: 'image/jpeg', data: 'bWFkZS11cA' });
  await tablet.setUp('Bob', 'Tablet');
  const invite = await tablet.call('join_start');
  const admitted = await mine.call('admit', { space, code: invite.code, person: null });
  await tablet.call('join_card', { code: admitted.code });
  await tablet.open(admitted.welcome);

  await signIn(page, tablet, 'Bob', 'Tablet');
  await page.click('.tabs .tab:has-text("With Bob")');
  await page.click('.row:has(.title:text-is("Passport"))');
  await expect(page.locator('.files .row .sub')).toContainText('Not on this device yet');
  // The file that let this device in showed the other one is up to date.
  await expect(page.locator('.files .caution')).toHaveCount(0);
  await page.click('button[aria-label="Open passport.jpg"]');
  await expect(page.locator('.sheet')).toContainText('has not arrived on this device yet');
});

test('a device not known to be up to date is named before a file is attached', async ({ page, device }) => {
  const [mine, tablet] = [await device(), await device()];
  const space = await mine.setUp('Bob', 'Phone');
  await mine.add(space, 'note', { title: 'Passport' });
  await tablet.setUp('Bob', 'Tablet');
  const invite = await tablet.call('join_start');
  const admitted = await mine.call('admit', { space, code: invite.code, person: null });
  await tablet.call('join_card', { code: admitted.code });
  await tablet.open(admitted.welcome);

  // Nothing has come back from the tablet yet, so what it runs is not known.
  await signIn(page, mine, 'Bob', 'Phone');
  await page.click('.row:has(.title:text-is("Passport"))');
  await expect(page.locator('.files .caution')).toContainText('Bob (Tablet) is not known to have a Top Drawer new enough');

  // A file from it says what it runs, and the warning goes.
  await mine.open(await tablet.send(space));
  await page.reload();
  await page.fill('.gate input[type=password]', 'correct horse');
  await page.click('.gate button[type=submit]');
  await expect(page.locator('.files h2')).toBeVisible();
  await expect(page.locator('.files .caution')).toHaveCount(0);
});

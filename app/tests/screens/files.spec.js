// Passing files between two devices, on a computer (SPEC.md §9.1). The
// desktop app's own layer is faked; the shell behind it is real.
import { test, expect, signIn, pair, fakeDesktop, strips, WIDE, PASSPHRASE } from './helpers.js';

test.use({ viewport: WIDE });

async function twoDevices(device) {
  const [laptop, phone] = [await device(), await device()];
  const space = await laptop.setUp('Bob', 'Laptop');
  await phone.setUp('Bobbette', 'Phone');
  await pair(laptop, phone, space);
  return { laptop, phone, space };
}

test('only a file from another device is offered; Send is asked for once', async ({ page, device }) => {
  const { laptop, phone, space } = await twoDevices(device);
  const own = await laptop.send(space);
  await laptop.add(space, 'note', { title: 'From the laptop' });
  await phone.add(space, 'note', { title: 'From the phone' });
  const theirs = await phone.send(space);
  const now = Date.now();
  await fakeDesktop(page, [
    { name: 'junk.topdrawer', at: now - 60_000, data: 'bm90IG91cnM=' },
    { name: 'own.topdrawer', at: now - 120_000, data: own },
    { name: 'from-the-phone.topdrawer', at: now - 180_000, data: theirs },
  ]);
  await signIn(page, laptop);

  expect(await strips(page)).toEqual(['A file has arrived', '2 changes to send']);
  await expect(page.locator('#list .nudge:has-text("A file has arrived") .text')).toContainText('from-the-phone.topdrawer');
  await expect(page.locator('#list .nudge:has-text("to send") .text')).toContainText('Bobbette (Phone) does not have them yet.');

  // Sending: the strip goes at once, and the file can be copied or shown.
  await page.click('#list .nudge:has-text("to send") .go');
  await expect(page.locator('#layer .sheet h2')).toHaveText('Now send the file');
  expect(await strips(page)).toEqual(['A file has arrived']);
  await expect(page.locator('#layer .sheet .actions .btn')).toHaveText(['Copy the file', 'Show in folder']);
  await page.click('#layer .sheet .btn:has-text("Copy the file")');
  await expect(page.locator('#toast')).toContainText('Copied');
  expect(await page.evaluate(() => window.__fake.calls)).toContain('copy_saved');
  await page.keyboard.press('Escape');

  // Opening what arrived, and binning the file afterwards.
  await page.click('#list .nudge:has-text("A file has arrived") .go');
  await expect(page.locator('#layer .sheet')).toContainText('2 changes from Bobbette (Phone).');
  await expect(page.locator('#layer .sheet .btn:has-text("Send a file back")')).toBeVisible();
  // It says plainly that the file went in, and names what it touched.
  await expect(page.locator('#layer .sheet h2')).toHaveText('File opened: Mine');
  await expect(page.locator('#layer .touched .row .title')).toHaveText(['From the phone']);
  await expect(page.locator('#layer .touched .row .sub')).toHaveText(['New']);
  await page.click('#layer .sheet .btn:has-text("Move the file to the bin")');
  await expect(page.locator('#layer .sheet')).toContainText('Moved to the bin.');
  expect(await page.evaluate(() => window.__fake.files.map((f) => f.name))).not.toContain('from-the-phone.topdrawer');
  await page.click('#layer .sheet .btn:has-text("Done")');
  expect(await strips(page)).toEqual([]);
  await expect(page.locator('#list .row .title')).toHaveText(['From the laptop', 'From the phone']);
});

test('a device that only receives is asked to send a file back', async ({ page, device }) => {
  const { laptop, phone, space } = await twoDevices(device);
  for (const title of ['One', 'Two', 'Three']) {
    await phone.add(space, 'note', { title });
    await laptop.open(await phone.send(space));
  }
  await fakeDesktop(page);
  await signIn(page, laptop);
  expect(await strips(page)).toEqual(['Send a file back']);
  await expect(page.locator('#list .nudge .text')).toContainText('taken in 3 files');
  await page.click('#list .nudge .go');
  await expect(page.locator('#layer .sheet h2')).toHaveText('Now send the file');
  expect(await strips(page)).toEqual([]);

  // With nothing new, Send is still to be found under the space's menu.
  await page.keyboard.press('Escape');
  await page.click('.list-top .icon-btn');
  await expect(page.locator('#layer .sheet .row:has-text("Send a file") .sub')).toContainText('Nothing new');
});

// Found in use: a file opened from a chat while Top Drawer had been in the
// background brought the app forward and asked to unlock, and then nothing
// was taken in. The file had been used up while the lock was falling.
const openWith = (page, data, awayFor) => page.evaluate(async ({ data, awayFor }) => {
  let hidden = true;
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
  document.dispatchEvent(new Event('visibilitychange'));
  await new Promise((r) => setTimeout(r, awayFor));
  window.__fake.openedWith = data;
  hidden = false;
  document.dispatchEvent(new Event('visibilitychange'));
}, { data, awayFor });

test('a file opened while the app was away and locked is taken in after unlocking', async ({ page, device }) => {
  const { laptop, phone, space } = await twoDevices(device);
  await phone.add(space, 'note', { title: 'From the phone' });
  const theirs = await phone.send(space);
  await fakeDesktop(page);
  await page.clock.install();
  await signIn(page, laptop);

  const opened = openWith(page, theirs, 3 * 60 * 1000);
  await page.clock.fastForward('03:01');
  await opened;
  await page.fill('.gate form input[type=password]', PASSPHRASE);
  await page.click('.gate form button[type=submit]');
  await expect(page.locator('#layer .sheet')).toContainText('changes from Bobbette');
  await expect(page.locator('#list .row:has-text("From the phone")')).toBeVisible();
});

test('a file opened part way through a form waits until the form is done', async ({ page, device }) => {
  const { laptop, phone, space } = await twoDevices(device);
  await phone.add(space, 'note', { title: 'From the phone' });
  const theirs = await phone.send(space);
  await fakeDesktop(page);
  await page.clock.install();
  await signIn(page, laptop);
  await page.click('.list-top .add');
  await page.click('.sheet .row:has-text("Note")');
  await page.fill('form.edit [aria-label="Title"]', 'Half written');

  const opened = openWith(page, theirs, 1000);
  await page.clock.fastForward('00:02');
  await opened;
  await expect(page.locator('#toast')).toContainText('when you have finished');
  await expect(page.locator('form.edit [aria-label="Title"]')).toHaveValue('Half written');
  await page.click('.dock button');
  await expect(page.locator('#layer .sheet')).toContainText('changes from Bobbette');
  await page.click('#layer .sheet button:has-text("Close"), #layer .sheet button:has-text("Done"), #layer .sheet button:has-text("OK")');
  await expect(page.locator('#list .row:has-text("Half written")')).toBeVisible();
  await expect(page.locator('#list .row:has-text("From the phone")')).toBeVisible();
});

// Found in use: a file opened with the app on a phone brought the app
// forward and then nothing at all was said. Whatever the phone could not
// hand over is now said, and coming to the front is noticed either way.
test('a file the phone could not hand over is said, not passed by in silence', async ({ page, device }) => {
  const { laptop, phone, space } = await twoDevices(device);
  await phone.add(space, 'note', { title: 'From the phone' });
  const theirs = await phone.send(space);
  await fakeDesktop(page);
  await signIn(page, laptop);

  await page.evaluate(() => { window.__fake.problem = 'unreadable'; window.dispatchEvent(new Event('focus')); });
  await expect(page.locator('#layer .sheet h2')).toHaveText('That file could not be opened');
  await expect(page.locator('#layer .sheet')).toContainText('would not let Top Drawer read that file');
  await page.click('#layer .sheet button:has-text("Close")');

  await page.evaluate(() => { window.__fake.problem = 'large'; window.dispatchEvent(new Event('focus')); });
  await expect(page.locator('#layer .sheet')).toContainText('too large');
  await page.click('#layer .sheet button:has-text("Close")');

  // Brought to the front with a file, with no word that it had been hidden.
  await page.evaluate((data) => { window.__fake.openedWith = data; window.dispatchEvent(new Event('focus')); }, theirs);
  await expect(page.locator('#layer .sheet h2')).toContainText('File opened');
  await page.click('#layer .touched .row:has-text("From the phone")');
  await expect(page.locator('#app .hero-item h1')).toHaveText('From the phone');
});

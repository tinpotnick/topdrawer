// Passing files between two devices, on a computer (SPEC.md §9.1). The
// desktop app's own layer is faked; the shell behind it is real.
import { test, expect, signIn, pair, fakeDesktop, strips, WIDE } from './helpers.js';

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

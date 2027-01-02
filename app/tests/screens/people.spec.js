// People and devices, and the codes that let a device in (SPEC.md §7.4,
// §7.9).
import { test, expect, signIn, pair, PHONE } from './helpers.js';

test.use({ viewport: PHONE });

test('People and devices says how files between the devices are locked', async ({ page, device }) => {
  const [mine, hers] = [await device(), await device()];
  const space = await mine.setUp('Bob', 'Phone');
  await hers.setUp('Bobbette', 'Phone');
  await pair(mine, hers, space);
  const alone = await mine.call('new_space', { name: 'Work' });
  await signIn(page, mine, 'Bob', 'Phone');

  await page.click('.tab:has-text("Mine")');
  await page.click('button.where');
  await expect(page.locator('h1')).toHaveText('People and devices');
  await expect(page.locator('.locks')).toContainText('locked and signed in two separate ways');

  // A space on this device only passes no files, so says nothing of it.
  expect((await mine.call('members', { space: alone })).both_locks).toBe(null);
});

test('the joining code, with its longer key, fits the screen as one square', async ({ page, device }, testInfo) => {
  const d = await device();
  await d.setUp('Bob', 'Phone');
  await signIn(page, d, 'Bob', 'Phone');
  await page.click('button[aria-label="New space"]');
  await page.click('.row:has(.title:text-is("Join a space"))');
  const qr = page.locator('.qr.fine');
  await expect(qr).toBeVisible();
  // Once the screen has finished sliding in.
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  const box = await qr.boundingBox();
  // As wide as the screen allows, square, and nothing pushed off the side.
  expect(box.width).toBeGreaterThan(PHONE.width - 60);
  expect(Math.abs(box.width - box.height)).toBeLessThan(2);
  // Dark on white whatever the theme, with the quiet border a camera needs.
  expect(await qr.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe('rgb(255, 255, 255)');
  const invite = await d.call('join_start');
  expect(invite.code).toMatch(/^TDJOIN:2:[0-9A-Z$%*+\-./:]+$/);
  const side = invite.qr.length;
  expect(await qr.locator('svg').getAttribute('viewBox')).toBe(`0 0 ${side + 8} ${side + 8}`);
  await page.screenshot({ path: testInfo.outputPath('join.png') });
});

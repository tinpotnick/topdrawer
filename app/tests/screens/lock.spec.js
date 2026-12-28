// Locking must never cost someone what they were in the middle of typing.
// Found in use: a policy took so long to fill in that Save was refused, and
// the only way on was to go out, unlock, and type it all again.
import { test, expect, signIn, PHONE, PASSPHRASE } from './helpers.js';

test.use({ viewport: PHONE });

const startPolicy = async (page) => {
  await page.click('.fab');
  await page.click('.sheet .row:has-text("Policy")');
  await page.waitForSelector('form.edit');
  await page.fill('form.edit [aria-label="Title"]', 'Home insurance');
};

const unlock = async (page) => {
  await expect(page.locator('#cover')).toContainText('What you were doing is still here.');
  await page.fill('#cover input[type=password]', PASSPHRASE);
  await page.click('#cover button[type=submit]');
  await expect(page.locator('#cover')).toBeEmpty();
};

test('the store locks itself under a half-filled form: Save asks to unlock, then saves', async ({ page, device }) => {
  const d = await device();
  await signIn(page, d);
  await startPolicy(page);
  // The store locks underneath, as it does when nothing is asked of it.
  await d.call('lock');
  await page.click('.dock button');
  // Locked means out of sight and out of reach, not gone.
  // The cover is drawn a moment after the press, once the store has answered.
  await expect.poll(() => page.locator('form.edit').evaluate((f) => f.closest('[inert]') !== null)).toBe(true);
  // A wrong passphrase is refused where it was typed.
  await page.fill('#cover input[type=password]', 'not the one');
  await page.click('#cover button[type=submit]');
  await expect(page.locator('#cover p.error')).not.toBeEmpty();
  await unlock(page);
  await expect(page.locator('.hero-item h1')).toHaveText('Home insurance');
  expect((await d.overview()).spaces[0].items).toBe(1);
});

test('left alone part way through, the form is covered and comes back as it was', async ({ page, device }) => {
  await page.clock.install();
  await signIn(page, await device());
  await startPolicy(page);
  await page.clock.fastForward('06:00');
  await unlock(page);
  await expect(page.locator('form.edit [aria-label="Title"]')).toHaveValue('Home insurance');
  await page.click('.dock button');
  await expect(page.locator('.hero-item h1')).toHaveText('Home insurance');
});

test('typing for longer than the store waits does not lock it', async ({ page, device }) => {
  await page.clock.install();
  const d = await device();
  await signIn(page, d);
  await startPolicy(page);
  const asked = [];
  page.on('request', (r) => { if (r.url().endsWith('/call')) asked.push(JSON.parse(r.postData()).command); });
  for (let minute = 0; minute < 4; minute += 1) {
    await page.clock.fastForward('01:30');
    await page.locator('form.edit [aria-label="Title"]').pressSequentially('x');
  }
  // The store was told that someone was still there, and nothing else.
  expect(asked.length).toBeGreaterThan(2);
  expect(new Set(asked)).toEqual(new Set(['status']));
  await expect(page.locator('#cover')).toBeEmpty();
});

test('left alone with nothing typed, everything is put away as before', async ({ page, device }) => {
  await page.clock.install();
  const d = await device();
  const space = await d.setUp();
  await d.add(space, 'login', { title: 'Shop', password: ['secret', 'made-up-word'] });
  await signIn(page, d);
  await page.click('.row:has-text("Shop")');
  await page.waitForSelector('.hero-item');
  await page.clock.fastForward('06:00');
  await page.waitForSelector('.gate form');
  await expect(page.locator('#cover')).toBeEmpty();
  expect(await page.innerText('body')).not.toContain('Shop');
});

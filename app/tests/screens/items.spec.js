// Adding things on a phone: a made-up password, a verification code, and
// what subscriptions come to.
import { test, expect, signIn, fakeDesktop, PHONE } from './helpers.js';

test.use({ viewport: PHONE });

const addOf = async (page, type) => {
  await page.click('.fab');
  await page.click(`.sheet .row:has-text("${type}")`);
  await page.waitForSelector('form.edit');
};

test('a password is made, random or of words, and put in the box', async ({ page, device }) => {
  await signIn(page, await device());
  await addOf(page, 'Login');
  await page.fill('form.edit [aria-label="Title"]', 'Shop');
  await page.click('form.edit button:has-text("Make one")');
  const made = page.locator('.sheet .made');
  await expect(made).toHaveText(/^\S{20}$/);
  const first = await made.textContent();
  await page.click('.sheet button:has-text("Another")');
  await expect(made).not.toHaveText(first);

  await page.selectOption('.sheet select[aria-label="Kind"]', 'words');
  await page.selectOption('.sheet select[aria-label="How many words"]', '5');
  await expect(made).toHaveText(/^[A-Z][a-z]+(-[a-z]+){4}-\d\d$/);
  await expect(page.locator('.sheet select[aria-label="How long"]')).toBeHidden();
  const words = await made.textContent();
  await page.click('.sheet button:has-text("Use this")');
  await expect(page.locator('form.edit [aria-label="Password"]')).toHaveValue(words);

  await page.click('.dock button');
  await expect(page.locator('.hero-item h1')).toHaveText('Shop');
  // Saved, and hidden until asked for.
  await expect(page.locator('.value.secret')).not.toContainText(words);
  await page.click('button[aria-label="Show Password"]');
  await expect(page.locator('.value.secret')).toHaveText(words);
});

test('a verification code is shown, and its setup key is not', async ({ page, device }) => {
  await signIn(page, await device());
  await addOf(page, 'Login');
  await page.fill('form.edit [aria-label="Title"]', 'Example Bank');
  await page.fill('form.edit [aria-label="Verification code"]', 'GEZDGNBVGY3TQOJQ');
  await page.click('.dock button');
  await expect(page.locator('.value.otp')).toHaveText(/^\d{3} \d{3}$/);
  expect(await page.innerText('body')).not.toContain('GEZD');

  // Something that is not a setup key is refused.
  await page.click('.dock button:has-text("Edit")');
  await page.fill('form.edit [aria-label="Verification code"]', 'hello 1890');
  await page.click('.dock button');
  await expect(page.locator('form.edit p.error')).toContainText('setup key');
});

test('subscription costs are amounts, and are added up', async ({ page, device }) => {
  const d = await device();
  const space = await d.setUp();
  await d.add(space, 'subscription', { title: 'Breakdown cover', cost: ['money', '£120'], every: 'year' });
  await d.add(space, 'subscription', { title: 'Gym', cost: ['money', '£30'] });
  await signIn(page, d);

  await addOf(page, 'Subscription');
  await page.fill('form.edit [aria-label="Title"]', 'Films');
  await page.fill('form.edit [aria-label="Cost"]', 'nine pounds');
  await page.selectOption('form.edit [aria-label="Paid"]', 'month');
  await page.click('.dock button');
  await expect(page.locator('form.edit p.error')).toContainText('not an amount');
  await page.fill('form.edit [aria-label="Cost"]', '9.99');
  await page.click('.dock button');
  await expect(page.locator('.hero-item h1')).toHaveText('Films');
  await page.goBack();

  const strip = page.locator('button.nudge:has-text("Subscriptions")');
  await expect(strip).toContainText('£19.99 a month, with 1 not counted');
  await expect(page.locator('.row:has-text("Breakdown cover") .sub')).toHaveText('£120 a year');
  await strip.click();
  await expect(page.locator('.sheet .total strong')).toHaveText(['£19.99', '£239.88']);
  await expect(page.locator('.sheet .row:has-text("Breakdown cover") .amount')).toHaveText('£10');
  await expect(page.locator('.sheet .row:has-text("Gym") .sub')).toHaveText('It does not say how often it is paid.');
  await page.click('.sheet .row:has-text("Gym")');
  await expect(page.locator('.hero-item h1')).toHaveText('Gym');
});

test('a web address in an item is opened in the browser, by naming the item and not the address', async ({ page, device }) => {
  const d = await device();
  const space = await d.setUp();
  const id = await d.add(space, 'login', { title: 'Shop', url: ['url', 'shop.example/account'], username: 'bob' });
  await fakeDesktop(page);
  await signIn(page, d);
  await page.click('.row:has-text("Shop")');
  await page.waitForSelector('.hero-item');
  await expect(page.locator('button[aria-label^="Open "]')).toHaveCount(1);
  await page.click('button[aria-label="Open Web address in your browser"]');
  expect(await page.evaluate(() => window.__fake.site)).toEqual({ space, item: id, field: 'url' });
  // The store gives the address for that field, made whole, and no other.
  expect((await d.call('site', { space, item: id, field: 'url' })).url).toBe('https://shop.example/account');
});

test('a policy and a subscription have a web address to fill in', async ({ page, device }) => {
  await signIn(page, await device());
  for (const type of ['Policy', 'Subscription']) {
    await addOf(page, type);
    await expect(page.locator('form.edit [aria-label="Web address"]')).toBeVisible();
    await page.goBack();
  }
});

test('an item is pinned to the top from its menu, and unpinned again', async ({ page, device }) => {
  const d = await device();
  const space = await d.setUp();
  await d.add(space, 'login', { title: 'Apples' });
  await d.add(space, 'policy', { title: 'Car insurance' });
  await d.add(space, 'note', { title: 'Zoo pass' });
  await signIn(page, d);
  const headings = () => page.$$eval('.lists > h2', (h) => h.map((x) => x.textContent));
  const titles = () => page.$$eval('.lists .row .title', (t) => t.map((x) => x.textContent));
  expect(await headings()).toEqual(['In Mine']);

  await page.click('.row:has-text("Zoo pass")');
  await page.click('button[aria-label="More for Zoo pass"]');
  await page.click('.sheet .row:has-text("Pin to the top")');
  await page.goBack();
  await expect(page.locator('.lists > h2').first()).toHaveText('Pinned');
  expect(await headings()).toEqual(['Pinned', 'Everything else']);
  expect(await titles()).toEqual(['Zoo pass', 'Apples', 'Car insurance']);

  // Searching looks in both lists, and shows only the ones with a match.
  await page.fill('input[type=search]', 'car');
  expect(await headings()).toEqual(['Everything else']);
  await page.fill('input[type=search]', '');

  await page.click('.row:has-text("Zoo pass")');
  await page.click('button[aria-label="More for Zoo pass"]');
  await page.click('.sheet .row:has-text("Unpin")');
  await page.goBack();
  await expect(page.locator('.lists > h2')).toHaveText(['In Mine']);
  expect(await titles()).toEqual(['Apples', 'Car insurance', 'Zoo pass']);
});

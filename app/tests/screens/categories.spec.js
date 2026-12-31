// The space by category, and by kind within a category (SPEC.md §21).
import { test, expect, signIn, fakeDesktop, WIDE, PHONE, inDays } from './helpers.js';

test.use({ viewport: PHONE });

async function sortedSpace(device) {
  const d = await device();
  const space = await d.setUp();
  await d.add(space, 'login', { title: 'Aviva', category: 'Insurance' });
  await d.add(space, 'policy', { title: 'Car insurance', category: 'insurance', renewal: ['date', inDays(10)] });
  await d.add(space, 'policy', { title: 'Home insurance', category: 'Insurance', renewal: ['date', inDays(200)] });
  await d.add(space, 'login', { title: 'GitHub', category: 'Dev' });
  await d.add(space, 'login', { title: 'Server', category: 'Dev' });
  await d.add(space, 'login', { title: 'Library', category: 'Uni' });
  await d.add(space, 'note', { title: 'Wifi' });
  await d.add(space, 'login', { title: 'Bank' });
  return { d, space };
}

const titles = (page) => page.$$eval('.lists .row .title', (t) => t.map((x) => x.textContent));

test('nothing about categories shows until something has one', async ({ page, device }) => {
  const d = await device();
  const space = await d.setUp();
  await d.add(space, 'login', { title: 'Bank' });
  await signIn(page, d);
  await expect(page.locator('.views')).toHaveCount(0);
  await expect(page.locator('.cat-grid')).toBeHidden();
});

test('a space is seen by category, then by kind within one', async ({ page, device }) => {
  const { d } = await sortedSpace(device);
  await signIn(page, d);

  // Items first, as before; Categories is one press away, in the search.
  await expect(page.locator('.views button[aria-pressed="true"]')).toHaveText('Items');
  expect((await titles(page)).length).toBe(8);
  await page.click('.views button:has-text("Categories")');

  // A card each, in letter order, the same word in another case counted
  // together, and what has no category last.
  await expect(page.locator('.cat .cat-name')).toHaveText(['Dev', 'Insurance', 'Uni', 'No category']);
  await expect(page.locator('.cat .cat-count')).toHaveText(['2 items', '3 items', '1 item', '2 items']);
  await expect(page.locator('.cat:has-text("Insurance") .cat-sub')).toHaveText('1 login, 2 policies');
  await expect(page.locator('.cat .tag')).toHaveText(['Due soon']);
  await expect(page.locator('.cat:has-text("Insurance") .tag')).toBeVisible();
  // The list, its kinds and what is coming up are out of the way.
  await expect(page.locator('.lists')).toBeHidden();
  await expect(page.locator('.sift')).toBeHidden();
  await expect(page.locator('.due-card')).toBeHidden();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

  // Into one: its items, a line saying so, and only the kinds it has.
  await page.click('.cat:has-text("Insurance")');
  await expect(page.locator('.views button[aria-pressed="true"]')).toHaveText('Items');
  await expect(page.locator('.picked')).toContainText('Category: Insurance');
  expect(await titles(page)).toEqual(['Aviva', 'Car insurance', 'Home insurance']);
  await expect(page.locator('.chip')).toHaveText(['All', 'Logins', 'Policies']);
  await page.click('.chip:has-text("Policies")');
  expect(await titles(page)).toEqual(['Car insurance', 'Home insurance']);

  // Show all: everything again, and the kind chosen no longer narrows it away.
  await page.click('.picked button:has-text("Show all")');
  await expect(page.locator('.picked')).toBeHidden();
  await expect(page.locator('.chip')).toHaveText(['All', 'Logins', 'Policies', 'Notes']);
  expect(await titles(page)).toEqual(['Car insurance', 'Home insurance']);
  await page.click('.chip:has-text("All")');
  expect((await titles(page)).length).toBe(8);

  // Typing while the categories are showing searches everything, by category name too.
  await page.click('.views button:has-text("Categories")');
  await page.fill('input[type=search]', 'dev');
  await expect(page.locator('.cat-grid')).toBeHidden();
  expect(await titles(page)).toEqual(['GitHub', 'Server']);
  await page.fill('input[type=search]', '');
  await expect(page.locator('.cat')).toHaveCount(4);

  // What has no category can be gone through, to give it one.
  await page.click('.cat:has-text("No category")');
  expect(await titles(page)).toEqual(['Bank', 'Wifi']);
});

test('a category is given while editing, from those already in use', async ({ page, device }) => {
  const { d } = await sortedSpace(device);
  await signIn(page, d);
  await page.click('.row:has-text("Bank")');
  await page.click('button[aria-label="Edit"], button:has-text("Edit")');
  const box = page.locator('form.edit [aria-label="Category"]');
  await expect(box).toHaveAttribute('list', 'categories');
  expect(await page.$$eval('#categories option', (o) => o.map((x) => x.value))).toEqual(['Dev', 'Insurance', 'Uni']);
  await box.fill('Money');
  await page.click('.dock button');
  // Saving goes back to the item by itself; wait for that before going on.
  await expect(page.locator('.hero-item h1')).toHaveText('Bank');
  await expect(page.locator('form.edit')).toHaveCount(0);
  await page.goBack();
  await page.click('.views button:has-text("Categories")');
  await expect(page.locator('.cat .cat-name')).toHaveText(['Dev', 'Insurance', 'Money', 'Uni', 'No category']);
  await page.click('.cat:has-text("Insurance")');
});

// Found in use: the phone's back button closed the app from anywhere but
// an item. It now goes back one step from wherever it is.
test('the back button goes one step back, and leaves only from the first screen', async ({ page, device }) => {
  const { d } = await sortedSpace(device);
  await fakeDesktop(page);
  await signIn(page, d);
  const back = () => page.evaluate(() => window.__fake.back());
  const left = () => page.evaluate(() => window.__fake.calls.filter((c) => c === 'leave').length);

  // Out of a category to the categories, and from those to the items.
  await page.click('.views button:has-text("Categories")');
  await page.click('.cat:has-text("Insurance")');
  await expect(page.locator('.picked')).toBeVisible();
  await back();
  await expect(page.locator('.cat')).toHaveCount(4);
  await back();
  await expect(page.locator('.views button[aria-pressed="true"]')).toHaveText('Items');
  await expect(page.locator('.lists .row')).toHaveCount(8);
  expect(await left()).toBe(0);

  // A panel over an item closes first; then the item; the app is still there.
  await page.click('.row:has-text("Bank")');
  await page.click('button[aria-label="More for Bank"]');
  await expect(page.locator('#layer .sheet')).toBeVisible();
  await back();
  await expect(page.locator('#layer .sheet')).toHaveCount(0);
  await expect(page.locator('.hero-item h1')).toHaveText('Bank');
  await back();
  await expect(page.locator('.lists .row')).toHaveCount(8);
  expect(await left()).toBe(0);

  // From the first screen, with nothing open, the app is put away.
  await back();
  await expect.poll(left).toBe(1);
});

test.describe('in a wide window', () => {
  test.use({ viewport: WIDE });
  test('the categories are in the list column, and an item opens beside them', async ({ page, device }) => {
    const { d } = await sortedSpace(device);
    await signIn(page, d);
    await page.click('#list .views button:has-text("Categories")');
    await expect(page.locator('#list .cat')).toHaveCount(4);
    await page.click('#list .cat:has-text("Dev")');
    await page.click('#list .row:has-text("GitHub")');
    await expect(page.locator('#app .hero-item h1')).toHaveText('GitHub');
    await expect(page.locator('#list .picked')).toContainText('Dev');
  });
});

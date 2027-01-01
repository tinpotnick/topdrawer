// A long list: letters to find the way, kinds to narrow it, and an order
// to choose (SPEC.md §20).
import { test, expect, signIn, WIDE, PHONE, inDays } from './helpers.js';

test.use({ viewport: PHONE });

const NAMES = ['Amazon', 'Apple', 'Bank', 'British Gas', 'Council tax', 'Dentist', 'Électricité', 'Gym', 'Netflix', 'Octopus', 'Zoo', '3 mobile'];

async function longList(device) {
  const d = await device();
  const space = await d.setUp();
  for (const title of NAMES) await d.add(space, 'login', { title });
  await d.add(space, 'policy', { title: 'Car insurance', renewal: ['date', inDays(10)] });
  await d.add(space, 'policy', { title: 'Home insurance', renewal: ['date', inDays(40)] });
  await d.add(space, 'note', { title: 'Wifi' });
  return { d, space };
}

const titles = (page) => page.$$eval('.lists .row .title', (t) => t.map((x) => x.textContent));
const letters = (page) => page.$$eval('.lists > h2', (h) => h.map((x) => x.textContent));
const rail = (page) => page.$$eval('.rail button', (b) => b.map((x) => x.textContent));

test('a short list has the kinds and the order too, and no letters', async ({ page, device }) => {
  const d = await device();
  const space = await d.setUp();
  for (const title of ['Apple', 'Bank', 'Zoo']) await d.add(space, 'login', { title });
  await signIn(page, d);
  expect(await letters(page)).toEqual(['In Mine']);
  await expect(page.locator('.rail')).toBeHidden();
  // The same row of kinds however little there is, so nobody has to
  // wonder where it went.
  await expect(page.locator('.chip')).toHaveText(['All', 'Logins', 'Policies', 'Subscriptions', 'IDs', 'Notes']);
  await expect(page.locator('.sorter')).toBeVisible();
  await page.click('.chip:has-text("Logins")');
  expect(await titles(page)).toEqual(['Apple', 'Bank', 'Zoo']);
  // A kind there is none of says so.
  await page.click('.chip:has-text("Policies")');
  await expect(page.locator('.lists .empty')).toHaveText('No policies in Mine.');
  await page.click('.chip:has-text("IDs")');
  await expect(page.locator('.lists .empty')).toHaveText('No IDs in Mine.');
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test('an empty space has no row of kinds', async ({ page, device }) => {
  const d = await device();
  await d.setUp();
  await signIn(page, d);
  await expect(page.locator('.empty')).toContainText('Nothing in Mine yet');
  await expect(page.locator('.sift')).toHaveCount(0);
});

test('a long list is filed under letters, with a rail down the side to jump by', async ({ page, device }) => {
  const { d } = await longList(device);
  await signIn(page, d);

  // Figures first, an accented letter with its plain one, only letters in use.
  expect(await letters(page)).toEqual(['#', 'A', 'B', 'C', 'D', 'E', 'G', 'H', 'N', 'O', 'W', 'Z']);
  expect(await rail(page)).toEqual(['#', 'A', 'B', 'C', 'D', 'E', 'G', 'H', 'N', 'O', 'W', 'Z']);
  expect((await titles(page)).slice(0, 4)).toEqual(['3 mobile', 'Amazon', 'Apple', 'Bank']);
  await expect(page.locator('.rail button[aria-current="true"]')).toHaveText('#');

  // It keeps out of the way of what is above the list, and shows once the letters are level with it.
  await expect(page.locator('.rail')).toBeHidden();
  await page.mouse.wheel(0, 400);
  await expect(page.locator('.rail')).toBeVisible();

  // The rail stays where it is while the list moves, and marks the letter being read.
  const before = await page.locator('.rail').boundingBox();
  await page.click('.rail button:has-text("B")');
  await expect(page.locator('.rail button[aria-current="true"]')).toHaveText('B');
  const head = await page.locator('.lists > h2.letter:has-text("B")').boundingBox();
  expect(head.y).toBeLessThan(40);
  // A late letter cannot come right to the top; it is on screen and is the one marked.
  await page.click('.rail button:has-text("N")');
  await expect(page.locator('.rail button[aria-current="true"]')).toHaveText('N');
  await expect(page.locator('.lists .row:has-text("Netflix")')).toBeInViewport();
  expect((await page.locator('.rail').boundingBox()).y).toBeCloseTo(before.y, 0);
  // It does not cover the rows, nor spill over the side.
  const row = await page.locator('.lists .row').first().boundingBox();
  expect(row.x + row.width).toBeLessThanOrEqual(before.x + 1);
  expect(before.x + before.width).toBeLessThanOrEqual(PHONE.width);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

  // A finger drawn down the rail goes through the letters, each shown large beside it.
  const box = await page.locator('.rail').boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + 6);
  await page.mouse.down();
  await expect(page.locator('.rail-letter')).toHaveText('#');
  await page.mouse.move(box.x + box.width / 2, box.y + box.height - 6, { steps: 5 });
  await expect(page.locator('.rail-letter')).toHaveText('Z');
  await page.mouse.up();
  await expect(page.locator('.rail-letter')).toBeHidden();
  await expect(page.locator('.rail button[aria-current="true"]')).toHaveText('Z');

  // Searching down to a few takes the letters away again.
  await page.fill('input[type=search]', 'insurance');
  expect(await letters(page)).toEqual(['In Mine']);
  await expect(page.locator('.rail')).toBeHidden();
});

test('the list is narrowed by kind and put in another order', async ({ page, device }) => {
  const { d } = await longList(device);
  await signIn(page, d);

  // Only the kinds there are, and what is coming up while nothing is asked for.
  await expect(page.locator('.chip')).toHaveText(['All', 'Logins', 'Policies', 'Subscriptions', 'IDs', 'Notes']);
  await expect(page.locator('.due-card')).toHaveCount(1);

  await page.click('.chip:has-text("Policies")');
  await expect(page.locator('.chip[aria-pressed="true"]')).toHaveText('Policies');
  expect(await titles(page)).toEqual(['Car insurance', 'Home insurance']);
  await expect(page.locator('.rail')).toBeHidden();
  // What was asked for is at the top: the cards give way.
  await expect(page.locator('.due-card')).toHaveCount(1);
  await expect(page.locator('.due-card')).toBeHidden();

  // Search works inside the kind.
  await page.fill('input[type=search]', 'home');
  expect(await titles(page)).toEqual(['Home insurance']);
  await page.fill('input[type=search]', '');
  await page.click('.chip:has-text("All")');
  await expect(page.locator('.due-card')).toBeVisible();

  // Due soonest: dated ones first, soonest at the top, and no letters.
  await page.selectOption('.sorter select', 'due');
  expect((await titles(page)).slice(0, 3)).toEqual(['Car insurance', 'Home insurance', '3 mobile']);
  await expect(page.locator('.rail')).toBeHidden();
  await expect(page.locator('.due-card')).toBeHidden();
  expect(await letters(page)).toEqual(['In Mine']);

  // Recently changed: the one just edited comes first. The order is kept.
  await page.selectOption('.sorter select', 'changed');
  expect((await titles(page))[0]).toBe('Wifi');
  await page.reload();
  await page.fill('.gate form input[type=password]', 'correct horse');
  await page.click('.gate form button[type=submit]');
  await expect(page.locator('.sorter select')).toHaveValue('changed');
  await page.selectOption('.sorter select', 'az');
  await expect(page.locator('.sorter span')).toHaveText('A to Z');
  expect(await letters(page)).toContain('Z');
});

test.describe('in a wide window', () => {
  test.use({ viewport: WIDE });
  test('the rail sits at the edge of the list, not of the window', async ({ page, device }) => {
    const { d } = await longList(device);
    await signIn(page, d);
    await page.hover('#list .lists');
    await page.mouse.wheel(0, 400);
    await expect(page.locator('.rail')).toBeVisible();
    const pane = await page.locator('#list').boundingBox();
    const box = await page.locator('.rail').boundingBox();
    expect(box.x + box.width).toBeLessThanOrEqual(pane.x + pane.width);
    expect(box.x).toBeGreaterThan(pane.x + pane.width - 40);
    await page.click('.rail button:has-text("Z")');
    await expect(page.locator('.rail button[aria-current="true"]')).toHaveText('Z');
    await expect(page.locator('#list .row:has-text("Zoo")')).toBeInViewport();
  });
});

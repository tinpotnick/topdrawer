// What is coming up belongs to the device: a space shows only its own
// (SPEC.md §13.7).
import { test, expect, signIn, inDays, WIDE, PHONE } from './helpers.js';

async function twoSpaces(device) {
  const d = await device();
  const mine = await d.setUp();
  await d.add(mine, 'note', { title: 'Wifi', notes: 'On the fridge' });
  const home = await d.call('new_space', { name: 'Home' });
  await d.add(home, 'policy', { title: 'Car insurance', provider: 'Acme', renewal: ['date', inDays(2)] });
  return d;
}

test.describe('on a computer', () => {
  test.use({ viewport: WIDE });

  test('a date in another space is in the first column, not in this space', async ({ page, device }) => {
    await signIn(page, await twoSpaces(device));
    await page.click('.side-btn:has-text("Mine")');
    await expect(page.locator('#list .list-top h1')).toHaveText('Mine');
    await expect(page.locator('#list')).not.toContainText('Car insurance');
    await expect(page.locator('#list h2:has-text("Coming up")')).toHaveCount(0);

    await expect(page.locator('.side-btn:has-text("Coming up") .alert')).toHaveText('2 days');
    await expect(page.locator('.side-btn:has-text("Home") .dot')).toBeVisible();
    await expect(page.locator('.side-btn:has-text("Mine") .dot')).toHaveCount(0);

    await page.click('.side-btn:has-text("Coming up")');
    await expect(page.locator('#app h1')).toHaveText('Coming up');
    await expect(page.locator('#list')).toBeHidden();
    await expect(page.locator('#app .row .sub')).toContainText('in Home');

    // Opening it goes to its space, where its own card is shown.
    await page.click('#app .row:has-text("Car insurance")');
    await expect(page.locator('#app .hero-item h1')).toHaveText('Car insurance');
    await expect(page.locator('#list .list-top h1')).toHaveText('Home');
    await expect(page.locator('#list .due-card .title')).toHaveText('Car insurance');
  });
});

test.describe('on a phone', () => {
  test.use({ viewport: PHONE });

  test('the other space is marked, and a line leads to it', async ({ page, device }) => {
    await signIn(page, await twoSpaces(device));
    await page.click('.tab:has-text("Mine")');
    await expect(page.locator('.tab[aria-pressed="true"]')).toHaveText('Mine');
    await expect(page.locator('.tab:has(.dot)')).toHaveText('Home');
    await expect(page.locator('.due-card')).toHaveCount(0);
    await page.click('.more-in:has-text("1 in Home")');
    await expect(page.locator('.tab[aria-pressed="true"]')).toHaveText('Home');
    await expect(page.locator('.due-card .title')).toHaveText('Car insurance');
    await expect(page.locator('.tab .dot')).toHaveCount(0);
  });
});

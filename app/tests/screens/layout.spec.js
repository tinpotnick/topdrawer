// A wide window is laid out in columns; a narrow one is the phone's single
// column (SPEC.md §13.7).
import { test, expect, signIn, fakeDesktop, strips, WIDE, PHONE } from './helpers.js';

test.use({ viewport: WIDE });

async function withItems(device) {
  const d = await device();
  const space = await d.setUp();
  await d.add(space, 'login', { title: 'Bank', username: 'bob', password: ['secret', 'hunter2hunter2'] });
  await d.add(space, 'note', { title: 'Wifi', notes: 'On the fridge' });
  await d.add(space, 'subscription', { title: 'Films', cost: ['money', '9.99'], every: 'month' });
  return d;
}

test('an item opens beside the list, which stays', async ({ page, device }) => {
  await signIn(page, await withItems(device));
  await expect(page.locator('#side')).toBeVisible();
  await expect(page.locator('#list .list-top h1')).toHaveText('Mine');
  await expect(page.locator('#app .nothing')).toBeVisible();

  await page.click('#list .row:has-text("Bank")');
  await expect(page.locator('#app .hero-item h1')).toHaveText('Bank');
  await expect(page.locator('#list .row[aria-current="true"] .title')).toHaveText('Bank');

  // Moving from item to item does not pile up steps for the back button.
  const before = await page.evaluate(() => history.length);
  await page.click('#list .row:has-text("Wifi")');
  await expect(page.locator('#app .hero-item h1')).toHaveText('Wifi');
  await page.click('#list .row:has-text("Films")');
  await expect(page.locator('#app .hero-item h1')).toHaveText('Films');
  expect(await page.evaluate(() => history.length)).toBe(before);

  // What was typed in search is kept while moving about.
  await page.fill('.find input', 'wi');
  await page.click('#list .row:has-text("Wifi")');
  await expect(page.locator('#app .hero-item h1')).toHaveText('Wifi');
  await expect(page.locator('.find input')).toHaveValue('wi');
  await expect(page.locator('#list .row')).toHaveCount(1);
});

test('nothing pops up: a panel takes the right column', async ({ page, device }) => {
  await signIn(page, await withItems(device));
  await page.click('.list-top .add');
  const panel = page.locator('#layer .sheet');
  await expect(panel).toHaveAttribute('role', 'region');
  await expect(panel.locator('h2')).toHaveText('Add to Mine');
  await expect(page.locator('#list .list-top')).toBeVisible();
  // It sits in the last column, not over the whole window.
  const [layer, list] = [await page.locator('#layer').boundingBox(), await page.locator('#list').boundingBox()];
  expect(layer.x).toBeGreaterThanOrEqual(list.x + list.width - 1);
  await page.keyboard.press('Escape');
  await expect(panel).toHaveCount(0);

  // The arrow at the top goes back.
  await page.click('.list-top .icon-btn');
  await expect(panel.locator('h2')).toHaveText('Mine');
  await panel.locator('.bar .icon-btn').click();
  await expect(panel).toHaveCount(0);
});

test('what belongs to the device takes everything beside the first column', async ({ page, device }) => {
  await signIn(page, await withItems(device));
  const pressed = page.locator('#side .side-btn[aria-pressed="true"] .name');

  await page.click('.side-btn:has-text("This device")');
  await expect(page.locator('#layer .sheet h2')).toHaveText('This device');
  await expect(page.locator('#list')).toBeHidden();
  await expect(pressed).toHaveText('This device');
  await expect(page.locator('#layer .sheet .row .title')).toHaveText(['Backup', 'Open a file', 'Import', 'Export', 'Move to a new device', 'Change passphrase', 'Lock', 'About Top Drawer']);

  // What is opened from it still belongs to it.
  await page.click('#layer .sheet .row:has-text("Export")');
  await expect(page.locator('#layer .sheet h2')).toHaveText('Export');
  await expect(page.locator('#list')).toBeHidden();
  await expect(pressed).toHaveText('This device');
  await page.keyboard.press('Escape');
  await expect(page.locator('#list .list-top')).toBeVisible();

  // Backup wants attention (something is on this device alone), so it is
  // in the first column, and it is the one marked when it is open.
  await expect(page.locator('.side-btn:has-text("Backup") .alert')).toHaveText('Not set up');
  await page.click('.side-btn:has-text("Backup")');
  await expect(page.locator('#app h1')).toHaveText('Backup');
  await expect(page.locator('#list')).toBeHidden();
  await expect(pressed).toHaveText('Backup');

  // Choosing a space brings its list back.
  await page.click('.side-btn:has-text("Mine")');
  await expect(page.locator('#list .list-top')).toBeVisible();
});

test('a narrow window is the single column, and widening brings the columns back', async ({ page, device }) => {
  await signIn(page, await withItems(device));
  await page.setViewportSize(PHONE);
  await expect(page.locator('#side')).toBeHidden();
  await expect(page.locator('.hero.over h1')).toHaveText('Mine');
  await expect(page.locator('.fab')).toBeVisible();
  // On a phone the backup is a dot on the menu, and one strip while there
  // is no backup at all.
  await expect(page.locator('.tabs-line .icon-btn .dot')).toBeVisible();
  await expect(page.locator('.nudge strong').first()).toHaveText('Nothing here is backed up');

  await page.setViewportSize(WIDE);
  await expect(page.locator('#side')).toBeVisible();
  await expect(page.locator('#list .nudge:has-text("backed up")')).toHaveCount(0);
});

test('the keyboard: search, add, lock', async ({ page, device }) => {
  await signIn(page, await withItems(device));
  await page.keyboard.press('Control+f');
  await expect(page.locator('.find input')).toBeFocused();
  await page.keyboard.press('Control+n');
  await expect(page.locator('#layer .sheet h2')).toHaveText('Add to Mine');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+l');
  await expect(page.locator('.gate')).toBeVisible();
  await expect(page.locator('#side')).toBeHidden();
});

test('a new space made while an item is open is the one shown', async ({ page, device }) => {
  await signIn(page, await withItems(device));
  await page.click('#list .row:has-text("Bank")');
  await expect(page.locator('#app .hero-item h1')).toHaveText('Bank');
  await page.click('.side-btn:has-text("New space")');
  await page.click('#layer .sheet .row:has-text("Start a new space")');
  await page.fill('#layer .sheet input', 'Home');
  await page.click('#layer .sheet button[type=submit]');
  await expect(page.locator('#list .list-top h1')).toHaveText('Home');
  await expect(page.locator('#side .side-btn[aria-current="true"] .name')).toHaveText('Home');
});

test('the passphrase is changed from This device', async ({ page, device }) => {
  const d = await withItems(device);
  await signIn(page, d);
  await page.click('.side-btn:has-text("This device")');
  await page.click('#layer .sheet .row:has-text("Change passphrase")');
  const panel = page.locator('#layer .sheet');
  await expect(panel.locator('h2')).toHaveText('Change passphrase');
  // It belongs to the device, so it keeps the full width.
  await expect(page.locator('#list')).toBeHidden();
  const [current, fresh, again] = [panel.locator('input').nth(0), panel.locator('input').nth(1), panel.locator('input').nth(2)];

  await current.fill('not the one');
  await fresh.fill('a better passphrase');
  await again.fill('a different one');
  await panel.locator('button[type=submit]').click();
  await expect(panel.locator('p.error')).toHaveText('The two new passphrases are not the same.');
  await again.fill('a better passphrase');
  await panel.locator('button[type=submit]').click();
  await expect(panel.locator('p.error')).toHaveText('The passphrase you use now is not right.');
  await current.fill('correct horse');
  await panel.locator('button[type=submit]').click();
  await expect(page.locator('#toast')).toHaveText('Passphrase changed');
  await expect(panel).toHaveCount(0);

  // Locked, the old one is refused and the new one lets you in.
  await page.keyboard.press('Control+l');
  await page.fill('.gate form input', 'correct horse');
  await page.click('.gate form button[type=submit]');
  await expect(page.locator('.gate p.error')).toContainText('not right');
  await page.fill('.gate form input', 'a better passphrase');
  await page.click('.gate form button[type=submit]');
  await expect(page.locator('#list .row .title')).toHaveText(['Bank', 'Films', 'Wifi']);
});

test('About says where its one button leads, and nothing else asks for anything', async ({ page, device }) => {
  const d = await withItems(device);
  await fakeDesktop(page);
  await signIn(page, d);
  // Nowhere in a space is there anything about paying or thanking.
  expect(await page.innerText('body')).not.toMatch(/coffee|thanks|donat/i);
  expect((await strips(page)).join(' ')).not.toMatch(/coffee|thanks|donat/i);

  await page.click('.side-btn:has-text("This device")');
  await page.click('#layer .sheet .row:has-text("About Top Drawer")');
  const panel = page.locator('#layer .sheet');
  await expect(panel.locator('h2')).toHaveText('About Top Drawer');
  await expect(panel).toContainText('Version 9.9.9.');
  // The address is on the screen in full before the button is pressed.
  await expect(panel).toContainText('buymeacoffee.com/tinpotnick');
  await panel.locator('button:has-text("Buy me a coffee")').click();
  expect(await page.evaluate(() => window.__fake.opened)).toBe('coffee');
  // The app asks for a link by name; it never passes an address across.
  await panel.locator('.row:has-text("The guide")').click();
  expect(await page.evaluate(() => window.__fake.opened)).toBe('guide');
});

test('the page itself does not zoom under two fingers', async ({ page, device }) => {
  await signIn(page, await withItems(device));
  const view = await page.getAttribute('meta[name=viewport]', 'content');
  expect(view).toContain('user-scalable=no');
  expect(view).toContain('maximum-scale=1');
  // Scrolling is allowed; pinching and the double tap are not.
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).touchAction)).toBe('pan-x pan-y');
});

// A new device takes over from an old one (SPEC.md §7.8): one code each
// way, one file, and the old device is cleared.
import { test, expect, signIn, pair, strips, PHONE } from './helpers.js';

test.use({ viewport: PHONE });

const menu = async (page, row) => {
  await page.click('button[aria-label^="Top Drawer on"]');
  await page.click(`.sheet .row:has(.title:text-is("${row}"))`);
};

test('everything moves to a new device, and the old one is cleared', async ({ page, context, device }, testInfo) => {
  const [old, hers, fresh] = [await device(), await device(), await device()];
  const shared = await old.setUp('Bob', 'Old phone');
  await hers.setUp('Bobbette', 'Phone');
  await pair(old, hers, shared);
  const work = await old.call('new_space', { name: 'Work' });
  await old.add(work, 'note', { title: 'Door code' });
  await old.add(shared, 'note', { title: 'Bins' });
  await signIn(page, old, 'Bob', 'Old phone');

  // The new device: nothing on it yet, so it offers to bring things across.
  const second = await context.newPage();
  await signIn(second, fresh, 'Bob', 'New phone');
  expect(await strips(second)).toContain('Had Top Drawer on another device?');
  await second.click('.nudge:has-text("Had Top Drawer") .go');
  await second.click('.row:has(.title:text-is("This is the new device"))');
  await expect(second.locator('h1')).toHaveText('Show this code');
  await expect(second.locator('.qr svg')).toBeVisible();
  const theirs = (await fresh.overview()).moving.code;

  // The old device: scan it, see what goes, make the file.
  await menu(page, 'Move to a new device');
  await page.click('.row:has(.title:text-is("This is the old device"))');
  await page.fill('textarea', theirs);
  await page.click('button[type=submit]');
  await expect(page.locator('.item-head h1')).toHaveText('New phone');
  await expect(page.locator('.card .row .title')).toHaveText(['Mine', 'Work']);
  await page.click('text=Move everything to New phone');
  await expect(page.locator('h1').first()).toHaveText('Show this code');
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.click('text=Copy the code instead');
  const ours = await page.evaluate(() => navigator.clipboard.readText());
  expect(ours).toMatch(/^tdfrom:1:/);
  const [download] = await Promise.all([page.waitForEvent('download'), page.click('text=Send the file')]);
  expect(download.suggestedFilename()).toMatch(/^move-.*\.topdrawer$/);
  const file = testInfo.outputPath(download.suggestedFilename());
  await download.saveAs(file);
  await page.click('.btn.primary:has-text("Done")');
  await expect(page.locator('h1')).toHaveText('Moved to New phone');

  // The new device: scan the old one's code, open the file.
  await second.click('text=The old device has scanned it');
  await second.fill('textarea', ours);
  await second.click('button[type=submit]');
  await expect(second.locator('h1')).toHaveText('Open the file');
  const [chooser] = await Promise.all([second.waitForEvent('filechooser'), second.click('button:has-text("Open the file")')]);
  await chooser.setFiles(file);
  await expect(second.locator('.sheet h2')).toHaveText('Everything is here');
  await expect(second.locator('.sheet')).toContainText('The others in Mine do not know about this device yet.');
  await second.click('.sheet .btn:has-text("Later")');
  await expect(second.locator('.tabs .tab:not(.add)')).toHaveText(['Mine', 'Work']);
  await expect(second.locator('.row .title')).toHaveText('Bins');
  // Two changes: this device's second signing key, and that the old
  // device is no longer in the space.
  expect(await strips(second)).toEqual(['Nothing here is backed up', '2 changes to send']);

  // The other person's device takes the new one's first file as it is.
  const told = await hers.open(await fresh.send(shared));
  expect(told.removed.map((r) => r.device)).toEqual(['Old phone']);

  // The old device says what is left to do, and is cleared.
  await page.goBack();
  await expect(page.locator('.nudge strong:has-text("This device was moved to New phone")')).toBeVisible();
  await page.click('.nudge:has-text("was moved to") .go');
  await page.click('button:has-text("Clear this device")');
  await page.click('.sheet .btn.danger');
  await expect(page.locator('.gate form')).toBeVisible();
  expect((await old.call('status')).state).toBe('new');
});

test('a move that did not happen leaves the old device as it was', async ({ page, device }) => {
  const [old, fresh] = [await device(), await device()];
  const space = await old.setUp('Bob', 'Old phone');
  await old.add(space, 'note', { title: 'Bins' });
  await fresh.setUp('Bob', 'New phone');
  const code = (await fresh.call('move_start')).code;
  await old.call('move_make', { code });
  await signIn(page, old, 'Bob', 'Old phone');

  await menu(page, 'Move to a new device');
  await expect(page.locator('h1')).toHaveText('Moved to New phone');
  await page.click('text=The move did not happen');
  await page.click('.sheet .btn.danger');
  await expect(page.locator('h1')).toHaveText('Move to a new device');
  expect((await old.overview()).moved).toBeNull();
  expect((await old.overview()).spaces[0].devices).toBe(1);
});

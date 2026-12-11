// A backup made on one device and brought back on another (SPEC.md §8.5).
import { test, expect, signIn, PHONE } from './helpers.js';

test.use({ viewport: PHONE });

const menu = async (page, row) => {
  await page.click('button[aria-label^="Top Drawer on"]');
  await page.click(`.sheet .row:has(.title:text-is("${row}"))`);
};

test('five words, a backup file, and everything back on a new device', async ({ page, context, device }, testInfo) => {
  const old = await device();
  const space = await old.setUp();
  await old.add(space, 'login', { title: 'Bank', username: 'bob', password: ['secret', 'hunter2hunter2'] });
  await signIn(page, old);

  await menu(page, 'Backup');
  await page.click('text=Get my recovery words');
  await expect(page.locator('.words li')).toHaveCount(5);
  const words = (await page.locator('.words li').allTextContents()).join(' ');
  await page.click('text=I have written them down');
  await page.fill('textarea', words);
  await page.click('button[type=submit]');
  await expect(page.locator('text=Emergency sheet')).toBeVisible({ timeout: 60_000 });

  await page.click('.nudge .go');
  await page.fill('.sheet input', 'The blue memory stick');
  const [download] = await Promise.all([page.waitForEvent('download'), page.click('.sheet button[type=submit]')]);
  await expect(page.locator('.sheet h2')).toHaveText('Backup made');
  expect(download.suggestedFilename()).toMatch(/^topdrawer-backup-\d{4}-\d\d-\d\d-\d{4}\.topdrawer$/);
  const file = testInfo.outputPath(download.suggestedFilename());
  await download.saveAs(file);
  // The words themselves are not kept anywhere they could be read back.
  expect(JSON.stringify(await old.overview())).not.toContain(words.split(' ')[0]);

  // A new device.
  const fresh = await device();
  const second = await context.newPage();
  await signIn(second, fresh, 'Bob', 'New laptop');
  await menu(second, 'Backup');
  await second.click('text=I have a backup to bring back');
  const [chooser] = await Promise.all([second.waitForEvent('filechooser'), second.click('text=Open the file')]);
  await chooser.setFiles(file);

  await second.fill('textarea', 'abacus abdomen abdominal abide abiding');
  await second.click('button[type=submit]');
  await expect(second.locator('p.error')).not.toBeEmpty({ timeout: 60_000 });
  await second.fill('textarea', words);
  await second.click('button[type=submit]');
  await expect(second.locator('label.row.pick .title')).toHaveText('Mine', { timeout: 60_000 });
  await second.click('button[type=submit]');
  await expect(second.locator('.sheet h2')).toHaveText('Brought back');
  await second.click('.sheet .btn.primary');
  await expect(second.locator('.row .title')).toHaveText('Bank');
});

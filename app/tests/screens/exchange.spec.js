// Import from another app and export again (SPEC.md §16).
import { writeFileSync, readFileSync } from 'node:fs';
import { test, expect, signIn, PHONE } from './helpers.js';

test.use({ viewport: PHONE });

const menu = async (page, row) => {
  await page.click('button[aria-label^="Top Drawer on"]');
  await page.click(`.sheet .row:has(.title:text-is("${row}"))`);
};
const importFile = async (page, file) => {
  await menu(page, 'Import');
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('text=Choose the file')]);
  await chooser.setFiles(file);
};

test('a list of passwords comes in, goes out as Credential Exchange, and is not doubled', async ({ page, device }, testInfo) => {
  await signIn(page, await device());
  const csv = testInfo.outputPath('passwords.csv');
  writeFileSync(csv, [
    'name,url,username,password,note',
    'Council tax,https://council.example,bob,hunter2,',
    'Shop,https://shop.example,bob@example.com,"with, a comma",Loyalty card 1234',
    'Library,https://library.example,bob,quiet-please,',
  ].join('\n'));

  await importFile(page, csv);
  await expect(page.locator('.sheet h2')).toHaveText('Import these?');
  await page.click('.sheet button[type=submit]');
  await expect(page.locator('.sheet h2')).toHaveText('Imported');
  await expect(page.locator('.sheet')).toContainText('3 things added.');
  await page.click('.sheet .btn.primary');
  await expect(page.locator('.row .title')).toHaveText(['Council tax', 'Library', 'Shop']);

  await menu(page, 'Export');
  const [download] = await Promise.all([page.waitForEvent('download'), page.click('.sheet button[type=submit]')]);
  await expect(page.locator('.sheet h2')).toHaveText('File made');
  await expect(page.locator('.sheet')).toContainText('It holds 3 things.');
  expect(download.suggestedFilename()).toMatch(/\.cxf\.json$/);
  const out = testInfo.outputPath(download.suggestedFilename());
  await download.saveAs(out);
  const made = JSON.parse(readFileSync(out, 'utf8'));
  expect(made.accounts[0].items.map((i) => i.title).sort()).toEqual(['Council tax', 'Library', 'Shop']);
  await page.click('.sheet .btn.primary');

  await importFile(page, out);
  await expect(page.locator('.sheet h2')).toHaveText('Import these?');
  await page.click('.sheet button[type=submit]');
  await expect(page.locator('.sheet')).toContainText('0 things added. 3 were already here.');
  await page.click('.sheet .btn.primary');
  await expect(page.locator('.row .title')).toHaveCount(3);

  // Something that is not a list of passwords is refused in plain words.
  const junk = testInfo.outputPath('holiday.txt');
  writeFileSync(junk, 'Dear all, the weather is lovely.');
  await importFile(page, junk);
  await expect(page.locator('.sheet')).toContainText(/could not|not a file|cannot/i);
});

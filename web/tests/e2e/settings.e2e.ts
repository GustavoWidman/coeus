import { expect, test } from './fleet.ts';

test('it names the device and the account it is signed in as', async ({ open }) => {
	const page = await open('/settings', 100);
	await expect(page.locator('.facts').first()).toContainText('iphone');
	await expect(page.locator('.facts').first()).toContainText('gustavo@github');
});

test('an address the app had before opens it', async ({ open }) => {
	const page = await open('/device', 100);
	await expect(page.locator('h1').first()).toHaveText('settings');
});

test('a look picked here stands before anything is drawn, until the system decides again', async ({
	open
}) => {
	const page = await open('/settings', 100);
	const background = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
	const system = await background();
	await page.getByRole('radio', { name: 'dark' }).click();
	const dark = await background();
	expect(dark).not.toBe(system);

	// the theme is set by the page itself, not by the app that loads after it
	await page.route('**/assets/**.js', (r) => r.abort());
	await page.reload({ waitUntil: 'domcontentloaded' });
	expect(await background()).toBe(dark);
	await page.unroute('**/assets/**.js');

	await page.reload();
	await expect(page.getByRole('radio', { name: 'dark' })).toBeChecked();
	await page.getByRole('radio', { name: 'system' }).click();
	expect(await background()).toBe(system);
});

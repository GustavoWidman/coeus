import type { Page } from '@playwright/test';
import { expect, test } from './fleet.ts';

const title = (page: Page) => page.locator('main h1');

test.describe('on a phone', () => {
	test.skip(({ isMobile }) => !isMobile);

	const back = (page: Page) => page.locator('.bar .back');

	test('back from a machine returns to the fleet where it was left', async ({ open }) => {
		const page = await open('/', 10);
		const row = page.locator('main a', { hasText: 'oracle-2' }).last();
		await row.scrollIntoViewIfNeeded();
		const left = await page.evaluate(() => scrollY);
		expect(left).toBeGreaterThan(100);
		await row.click();
		await expect(page).toHaveURL(/\/machines\/oracle-2$/);
		await expect(title(page)).toHaveText('oracle-2');
		expect(await page.evaluate(() => scrollY)).toBe(0);
		await expect(back(page)).toHaveText('fleet');
		await back(page).click();
		await expect(page).toHaveURL(/\/$/);
		await expect.poll(() => page.evaluate(() => scrollY)).toBe(left);
	});

	test('the browser goes back and forward over the same screens', async ({ open }) => {
		const page = await open('/machines/lab', 10);
		await page.locator('a.running').click();
		await expect(title(page)).toHaveText('lab, job 61');
		await expect(back(page)).toHaveText('lab');
		await page.goBack();
		await expect(title(page)).toHaveText('lab');
		await page.goForward();
		await expect(title(page)).toHaveText('lab, job 61');
	});

	test('a link straight to a job leads back up to the fleet', async ({ open }) => {
		const page = await open('/machines/lab/jobs/60', 10);
		await back(page).click();
		await expect(page).toHaveURL(/\/machines\/lab$/);
		await back(page).click();
		await expect(page).toHaveURL(/\/$/);
	});

	test('the tabs go to the three places, and mark the one shown', async ({ open }) => {
		const page = await open('/', 10);
		const tabs = page.locator('.tabs');
		await tabs.getByText('deployments').click();
		await expect(page).toHaveURL(/\/deployments$/);
		await expect(tabs.locator('[aria-current=page]')).toHaveText('deployments');
		await page.locator('main a', { hasText: 'macs: ghostty for a terminal' }).first().click();
		await expect(title(page)).toHaveText('macs: ghostty for a terminal');
		await expect(tabs.locator('[aria-current=page]')).toHaveText('deployments');
		await tabs.getByText('settings').click();
		await expect(page).toHaveURL(/\/settings$/);
	});

	test('no screen is wider than the phone', async ({ open }) => {
		for (const path of [
			'/',
			'/deployments',
			'/deployments/2d2eef4459f7ebbf',
			'/machines/desktop-nixos',
			'/machines/desktop-nixos/jobs/88',
			'/settings'
		]) {
			const page = await open(path, 10);
			await expect(page.locator('h1').first()).toBeVisible();
			await page.waitForTimeout(300);
			const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
			expect(wide, path).toBeLessThanOrEqual(0);
		}
	});
});

test.describe('on a desktop', () => {
	test.skip(({ isMobile }) => isMobile);

	test('the machines stand beside every screen, the one shown marked', async ({ open }) => {
		const page = await open('/', 10);
		const side = page.locator('.side');
		await side.getByRole('link', { name: 'desktop-nixos' }).click();
		await expect(page).toHaveURL(/\/machines\/desktop-nixos$/);
		await expect(title(page)).toHaveText('desktop-nixos');
		await expect(side.locator('[aria-current=page]')).toContainText('desktop-nixos');
		await page.goBack();
		await expect(side.locator('[aria-current=page]')).toHaveText('fleet');
	});

	test('the keyboard finds a machine and opens it', async ({ open }) => {
		const page = await open('/', 10);
		await expect(title(page)).toBeVisible();
		await page.keyboard.press('Control+k');
		await expect(page.getByRole('combobox', { name: 'find or do' })).toBeFocused();
		await page.keyboard.type('oracle-2');
		await expect(page.locator('[role=option][aria-selected=true]')).toContainText('oracle-2');
		await page.keyboard.press('Enter');
		await expect(page).toHaveURL(/\/machines\/oracle-2$/);
		await expect(page.locator('dialog')).toHaveCount(0);
	});

	test('the arrows go round the dial, which reads the machine they stop at', async ({ open }) => {
		const page = await open('/', 10);
		const dial = page.getByRole('group', { name: 'the fleet' });
		await dial.getByRole('link').first().focus();
		await page.keyboard.press('ArrowRight');
		await expect(page.locator('.dial .mid').first()).toContainText('desktop-nixos');
		await page.keyboard.press('Enter');
		await expect(page).toHaveURL(/\/machines\/desktop-nixos$/);
	});
});

test('the way back puts a sheet away, and closing it returns to its button', async ({ open }) => {
	const page = await open('/machines/altar', 10);
	const deploy = page.getByRole('button', { name: 'deploy to altar' }).first();
	const sheet = page.getByRole('dialog', { name: 'deploy' });
	await deploy.focus();
	await page.keyboard.press('Enter');
	await expect(sheet).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(sheet).toHaveCount(0);
	await expect(deploy).toBeFocused();

	await page.evaluate(() => document.querySelector<HTMLElement>('a[href="/deployments"]')!.click());
	await expect(page).toHaveURL(/\/deployments$/);
	await page.getByRole('button', { name: 'deploy', exact: true }).first().click();
	await expect(sheet).toBeVisible();
	await page.evaluate(() => history.back());
	await expect(sheet).toHaveCount(0);
	await expect(page).toHaveURL(/\/machines\/altar$/);
});

test('the older jobs of a machine come with none left out', async ({ open }) => {
	const page = await open('/machines/lab', 10);
	const jobs = page.locator('.jobs a');
	const ids = () =>
		jobs.evaluateAll((all) => all.map((a) => Number(a.getAttribute('href')!.split('/').at(-1))));
	await expect(jobs.first()).toBeVisible();
	const few = (await ids()).length;
	await page.getByRole('button', { name: 'older jobs' }).click();
	await expect.poll(async () => (await ids()).length).toBeGreaterThan(few);
	const all = await ids();
	expect(all).toEqual(all.map((_, i) => all[0] - i));
});

test('older deployments come as the list nears its end', async ({ open }) => {
	const page = await open('/deployments', 10);
	const rows = page.locator('main li a');
	await expect(rows.first()).toBeVisible();
	const first = await rows.count();
	await page.evaluate(() => scrollTo({ top: document.documentElement.scrollHeight }));
	await expect.poll(() => rows.count()).toBeGreaterThan(first);
});

test('the list keeps to what is asked of it', async ({ open }) => {
	const page = await open('/deployments', 10);
	await page.getByRole('radio', { name: 'previews' }).click();
	await page.locator('.pick select').selectOption('failed');
	const rows = page.locator('main li a');
	await expect(rows.first()).toBeVisible();
	for (const text of await rows.allTextContents()) expect(text).toContain('failed');
});

test('a deployment no machine remembers says so', async ({ open }) => {
	const page = await open('/deployments/0000000000000000', 10);
	await expect(page.locator('main')).toContainText('No machine remembers this one.');
});

test('a deployment that did not come says why, and is asked for again', async ({ open, page }) => {
	const url = '**/api/deployments/0000000000000000';
	await page.route(url, (r) =>
		r.fulfill({ status: 503, contentType: 'application/json', body: '{"offline":true}' })
	);
	await open('/deployments/0000000000000000', 10);
	await expect(page.locator('main')).toContainText('It could not be read: no machine answers.');
	await page.unroute(url);
	await expect(page.locator('main')).toContainText('No machine remembers this one.', {
		timeout: 10_000
	});
});

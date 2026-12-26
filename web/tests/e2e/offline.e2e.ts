import { cp, mkdtemp, readdir, rename, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Page } from '@playwright/test';
import { BUILD, Fixture, expect, test } from './fleet.ts';

const dial = (page: Page) => page.getByRole('group', { name: 'the fleet' });
/** the notice comes five seconds after the last answer */
const stale = (page: Page) => page.locator('.stale');
const SOON = { timeout: 15_000 };

/** the fleet as the stream sent it, then kept on the device */
async function seen(page: Page) {
	await expect(dial(page)).toBeVisible();
	await page.waitForTimeout(1000);
}

test('with no machine to answer, the fleet stands as last seen and says so', async ({ open }) => {
	const page = await open('/', 10);
	await seen(page);
	await page.route('**/api/**', (r) => r.fulfill({ status: 530, body: '' }));
	await page.reload();
	await expect(dial(page)).toBeVisible();
	await expect(stale(page)).toContainText('No machine answers', SOON);
	await expect(stale(page)).toContainText('As of 15:00', SOON);
	await page.unroute('**/api/**');
	await expect(stale(page)).toHaveCount(0, { timeout: 20_000 });
});

test('a page whose files a deploy has yet to bring tries again until they are there', async ({
	page
}) => {
	const dir = await mkdtemp(join(tmpdir(), 'coeus-web-'));
	await cp(BUILD, dir, { recursive: true });
	const files = join(dir, '_app/immutable');
	const late = (await readdir(files)).filter((f) => /^Shell-.*\.js/.test(f));
	expect(late.length).toBeGreaterThan(0);
	for (const f of late) await rename(join(files, f), join(dir, f));
	const fleet = await Fixture.start(false, dir);
	try {
		await page.goto(fleet.base + '/');
		await page.waitForTimeout(2500);
		await expect(page.locator('main')).toHaveCount(0);
		for (const f of late) await rename(join(dir, f), join(files, f));
		await expect(dial(page)).toBeVisible(SOON);
	} finally {
		fleet.stop();
		await rm(dir, { recursive: true });
	}
});

test("the offline Worker's 503 reads as no machine answering too", async ({ open }) => {
	const page = await open('/', 10);
	await seen(page);
	await page.route('**/api/**', (r) =>
		r.fulfill({
			status: 503,
			headers: { 'content-type': 'application/json', 'coeus-offline': '1' },
			body: '{"offline":true}'
		})
	);
	await page.reload();
	await expect(stale(page)).toContainText('No machine answers', SOON);
});

test('a 503 the Worker did not mark is one failed request, not every machine gone', async ({
	open
}) => {
	const page = await open('/', 10);
	await seen(page);
	await page.route('**/api/**', (r) => r.fulfill({ status: 503, body: '' }));
	await page.reload();
	await expect(dial(page)).toBeVisible();
	await expect(stale(page)).toContainText('Reconnecting', SOON);
	await expect(stale(page)).not.toContainText('No machine answers');
});

test('a stream that breaks and is back at once says nothing', async ({ open }) => {
	const page = await open('/', 10);
	await seen(page);
	await page.route('**/api/stream', (r) => r.abort());
	await page.reload();
	await page.waitForTimeout(2000);
	await expect(stale(page)).toHaveCount(0);
	await page.unroute('**/api/stream');
	await page.waitForTimeout(6000);
	await expect(stale(page)).toHaveCount(0);
});

test.describe('the service worker', () => {
	// Playwright runs service workers in Chromium alone
	test.skip(({ browserName }) => browserName !== 'chromium');
	test.use({ serviceWorkers: 'allow' });

	/** a fixture of the test's own, served until the service worker has the build */
	async function installed(page: Page) {
		const fixture = await Fixture.start();
		await page.goto(fixture.base + '/');
		await page.evaluate(() => navigator.serviceWorker.ready.then(() => undefined));
		await seen(page);
		return fixture;
	}

	test('opens the app from its cache with the server stopped', async ({ page }) => {
		const fixture = await installed(page);
		fixture.stop();
		await page.reload();
		await expect(dial(page)).toBeVisible();
		await expect(stale(page)).toContainText('Reconnecting', SOON);
	});

	test('a build whose page names the files of another is not installed', async ({ page }) => {
		const fixture = await Fixture.start();
		try {
			const other = '<script type="module" src="/_app/immutable/index-another.js"></script>';
			let asked = 0;
			await page.context().route(`${fixture.base}/`, (r) => {
				// the first is the page itself, the second what the worker would keep
				if (asked++ === 0) return r.continue();
				return r.fulfill({ contentType: 'text/html', body: other });
			});
			await page.goto(fixture.base + '/');
			await expect.poll(() => asked).toBe(2);
			await expect
				.poll(() =>
					page.evaluate(async () => {
						const r = await navigator.serviceWorker.getRegistration();
						return !!(r?.installing || r?.waiting || r?.active);
					})
				)
				.toBe(false);
		} finally {
			fixture.stop();
		}
	});

	test('a new build another window let in waits until nobody looks', async ({ page }) => {
		const fixture = await installed(page);
		try {
			await page.reload();
			await seen(page);
			await page.evaluate(() => {
				Object.assign(window, { mine: true });
				navigator.serviceWorker.dispatchEvent(new Event('controllerchange'));
			});
			await page.waitForTimeout(500);
			expect(await page.evaluate(() => 'mine' in window)).toBe(true);
			const loaded = page.waitForEvent('load');
			await page.evaluate(() => {
				Object.defineProperty(document, 'hidden', { value: true, configurable: true });
				document.dispatchEvent(new Event('visibilitychange'));
			});
			await loaded;
			expect(await page.evaluate(() => 'mine' in window)).toBe(false);
		} finally {
			fixture.stop();
		}
	});

	test('a navigation answered 530 with no shell to serve gets the offline page', async ({
		page
	}) => {
		const fixture = await installed(page);
		try {
			await page.evaluate(async () => {
				for (const key of await caches.keys()) await (await caches.open(key)).delete('/');
			});
			await page.context().route(`${fixture.base}/`, (r) => r.fulfill({ status: 530, body: '' }));
			const res = await page.reload();
			expect(res?.status()).toBe(503);
			expect(await res?.headerValue('coeus-offline')).toBe('1');
			await expect(page.locator('h1')).toHaveText('No machine answers');
		} finally {
			fixture.stop();
		}
	});

	test('a navigation with no shell and no server gets the offline page', async ({ page }) => {
		const fixture = await installed(page);
		await page.evaluate(async () => {
			for (const key of await caches.keys()) await (await caches.open(key)).delete('/');
		});
		fixture.stop();
		await page.reload();
		await expect(page.locator('h1')).toHaveText('No machine answers');
		await expect(page.locator('.hosts')).toBeHidden();
	});
});

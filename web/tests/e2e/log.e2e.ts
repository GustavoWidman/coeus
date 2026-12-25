import type { Page } from '@playwright/test';
import { expect, test } from './fleet.ts';

const RUNNING = '/machines/lab/jobs/61';
const FAILED = '/machines/desktop-nixos/jobs/88';
/** 19,487 lines */
const LONG = '/machines/lab/jobs/45';

const lines = (page: Page) => page.locator('.log .line');
const last = (page: Page) =>
	lines(page)
		.last()
		.evaluate((l) => Number((l as HTMLElement).dataset.line));
/** how far the page is from its end, in pixels */
const fromEnd = (page: Page) =>
	page.evaluate(() => document.documentElement.scrollHeight - scrollY - innerHeight);
const toEnd = (page: Page, isMobile: boolean) =>
	isMobile
		? page.getByRole('button', { name: 'to the end' }).click()
		: page.getByRole('button', { name: /follow|to the end/ }).click();

test('it follows a job to its end until it is scrolled away', async ({ open, isMobile }) => {
	const page = await open(RUNNING, 10, 1);
	await expect(lines(page).first()).toBeAttached();
	await toEnd(page, isMobile);
	await expect.poll(() => fromEnd(page)).toBeLessThan(2);
	const first = await last(page);
	await expect.poll(() => last(page), { timeout: 8000 }).toBeGreaterThan(first);
	expect(await fromEnd(page)).toBeLessThan(2);

	await page.waitForTimeout(500);
	await page.evaluate(() => scrollBy({ top: -600 }));
	const left = await page.evaluate(() => scrollY);
	await page.waitForTimeout(3000);
	expect(await page.evaluate(() => scrollY)).toBe(left);
	expect(await fromEnd(page)).toBeGreaterThan(600);
});

test('lines that come before the browser tells of a scroll leave the reader there', async ({
	open,
	page,
	isMobile
}) => {
	await page.addInitScript(() => {
		addEventListener('scroll', (e) => 'late' in window && e.stopImmediatePropagation(), true);
	});
	await open(RUNNING, 10, 1);
	await expect(lines(page).first()).toBeAttached();
	await toEnd(page, isMobile);
	await expect.poll(() => fromEnd(page)).toBeLessThan(2);

	const left = await page.evaluate(() => {
		Object.assign(window, { late: true });
		scrollBy({ top: -600 });
		return scrollY;
	});
	await expect.poll(() => fromEnd(page), { timeout: 8000 }).toBeGreaterThan(640);
	expect(await page.evaluate(() => scrollY)).toBe(left);
});

test('a log of twenty thousand lines draws only the ones near the screen', async ({
	open,
	page,
	isMobile,
	browserName
}) => {
	// the most lines the page ever holds at once, not only once it settles
	await page.addInitScript(() => {
		const w = window as unknown as { most: number };
		w.most = 0;
		const lines = document.getElementsByClassName('line');
		new MutationObserver(() => (w.most = Math.max(w.most, lines.length))).observe(document, {
			childList: true,
			subtree: true
		});
	});
	await open(LONG, 100);
	await expect(lines(page).first()).toBeAttached();
	await toEnd(page, isMobile);
	await expect(page.locator('.log .end')).toContainText('end of the log');
	await expect(lines(page).last()).toBeVisible();
	const end = await last(page);
	expect(end).toBeGreaterThan(19_000);

	await page.evaluate(() => scrollTo({ top: document.documentElement.scrollHeight / 2 }));
	await expect.poll(() => last(page)).toBeLessThan(end * 0.8);
	expect(await last(page)).toBeGreaterThan(end * 0.2);
	expect(await page.evaluate(() => (window as unknown as { most: number }).most)).toBeLessThan(400);
	const nodes = await page.evaluate(() => {
		let n = 0;
		const walk = document.createTreeWalker(document, NodeFilter.SHOW_ALL);
		while (walk.nextNode()) n++;
		return n;
	});
	expect(nodes).toBeLessThan(2_500);

	if (browserName === 'chromium') {
		const cdp = await page.context().newCDPSession(page);
		await cdp.send('HeapProfiler.collectGarbage');
		await cdp.send('Performance.enable');
		const { metrics } = await cdp.send('Performance.getMetrics');
		const heap = metrics.find((m) => m.name === 'JSHeapUsedSize')!.value;
		expect(heap / 1_048_576).toBeLessThan(24);
	}
});

test('a failed job says why, and shows the line in its log', async ({ open }) => {
	const page = await open(FAILED, 10);
	const cause = page.locator('.cause');
	await expect(cause).toContainText('zfs-kernel-2.2.7-6.13 failed to build');
	await expect(cause).toContainText('configure: error: Unable to build an empty module.');
	await cause.getByRole('button', { name: 'show it in the log' }).click();
	const picked = page.locator('.line.picked');
	await expect(picked).toContainText('configure: error:');
	await expect(picked).toBeInViewport();
	await expect(page).toHaveURL(/#L\d+$/);

	// the address opens the log there again, for whoever it is sent to
	const url = page.url();
	await page.goto('about:blank');
	await page.goto(url);
	await expect(picked).toContainText('configure: error:');
	await expect(picked).toBeInViewport();
});

test('an address names a line even where the log leaves it out', async ({ open }) => {
	const page = await open(`${FAILED}#L34`, 10);
	const picked = page.locator('.line.picked');
	await expect(picked).toHaveAttribute('data-line', '33');
	await expect(picked).toBeInViewport();
});

test('a search steps from match to match', async ({ open, isMobile }) => {
	const page = await open(FAILED, 10);
	await expect(lines(page).first()).toBeAttached();
	if (isMobile) await page.getByRole('button', { name: 'search the log' }).click();
	const field = page.getByRole('searchbox', { name: 'search the log' });
	await field.fill('zfs');
	const count = page.locator('.find .count');
	await expect(count).toHaveText(/^1 of \d+$/);
	await expect(page.locator('mark.at').first()).toBeInViewport();
	await field.press('Enter');
	await expect(count).toHaveText(/^2 of \d+$/);
	await field.fill('no such words');
	await expect(count).toHaveText('none');

	// looked for no more, the log stands where the last match was
	await field.fill('zfs');
	await field.press('Enter');
	const at = page.locator('.line', { has: page.locator('mark.at') }).first();
	const line = Number(await at.getAttribute('data-line'));
	await field.fill('');
	const near = () =>
		lines(page).evaluateAll((all) =>
			all
				.filter((l) => l.getBoundingClientRect().bottom > 0)
				.filter((l) => l.getBoundingClientRect().top < innerHeight)
				.map((l) => Number((l as HTMLElement).dataset.line))
		);
	await expect(page.locator('mark')).toHaveCount(0);
	const seen = await near();
	expect(Math.min(...seen)).toBeLessThanOrEqual(line);
	expect(Math.max(...seen)).toBeGreaterThanOrEqual(line);
});

test('an address with a line of the log that is open goes to it', async ({ open }) => {
	const page = await open(FAILED, 10);
	await expect(lines(page).first()).toBeAttached();
	await page.evaluate(() => (location.hash = '#L60'));
	const picked = page.locator('.line.picked');
	await expect(picked).toHaveAttribute('data-line', '59');
	await expect(picked).toBeInViewport();
});

test('the arrows take the log back through its silent stretches', async ({ open }) => {
	const page = await open(FAILED, 10);
	await expect(lines(page).first()).toBeAttached();
	const time = page.getByRole('slider', { name: 'time in the log' });
	await time.focus();
	await page.keyboard.press('ArrowRight');
	const now = async () => Number(await time.getAttribute('aria-valuenow'));
	const max = Number(await time.getAttribute('aria-valuemax'));
	for (let i = 0; i < 70; i++) await page.keyboard.press('ArrowRight');
	await expect.poll(now).toBeGreaterThan(max * 0.8);
	for (let i = 0; i < 70; i++) await page.keyboard.press('ArrowLeft');
	await expect.poll(now).toBeLessThan(max * 0.1);
});

test('the lines of one build can be read alone', async ({ open, isMobile }) => {
	const page = await open(RUNNING, 10);
	await expect(lines(page).first()).toBeAttached();
	if (isMobile) await page.getByRole('button', { name: 'what to show' }).click();
	await page.getByRole('button', { name: /^systemd-257\.2/ }).click();
	await expect(page.locator('.log .phase')).toHaveCount(0);
	await expect(lines(page).first()).toContainText(/started|systemd|Compiling|Running/);
	if (isMobile) await expect(page.locator('.dock .at')).toContainText('one build');
	else await expect(page.locator('.tools .from')).toContainText('systemd-257.2');
});

test('the time of the job takes the log along', async ({ open }) => {
	const page = await open(FAILED, 10);
	await expect(lines(page).first()).toBeAttached();
	const time = page.getByRole('slider', { name: 'time in the log' });
	const box = (await time.boundingBox())!;
	await page.mouse.move(box.x + 4, box.y + box.height / 2);
	await page.mouse.down();
	await page.mouse.move(box.x + box.width * 0.7, box.y + box.height / 2, { steps: 8 });
	await page.mouse.up();
	await expect
		.poll(async () => Number(await time.getAttribute('aria-valuenow')))
		.toBeGreaterThan(20);
	await expect(page.locator('.log')).toBeInViewport();
	// it stands in the middle of the log, at what was printed then
	expect(await page.evaluate(() => scrollY)).toBeGreaterThan(1000);
});

test('a job no machine keeps says so', async ({ open }) => {
	const page = await open('/machines/lab/jobs/3', 10);
	await expect(page.locator('main')).toContainText('lab keeps no such job.');
	await page.getByRole('link', { name: 'See the ones it keeps.' }).click();
	await expect(page).toHaveURL(/\/machines\/lab$/);
});

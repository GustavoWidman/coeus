import type { Page } from '@playwright/test';
import { expect, test } from './fleet.ts';

/** how many builds are done, wherever the page says so first */
const built = async (page: Page) =>
	Number(/building ([\d,]+) of/.exec((await page.locator('main').textContent()) ?? '')?.[1]);

test('a build counts up while the page stays where it is', async ({ open, browserName }) => {
	const page = await open('/', 10, 1);
	await expect.poll(() => built(page)).toBeGreaterThan(0);
	const first = await built(page);
	// what moves by itself is what a person's finger misses
	const where = () =>
		page
			.locator('main h1, main h2')
			.evaluateAll((all) => all.map((e) => (e as HTMLElement).offsetTop));
	const placed = await where();
	if (browserName === 'chromium')
		await page.evaluate(() => {
			const w = window as unknown as { shifted: number };
			w.shifted = 0;
			new PerformanceObserver((list) => {
				for (const e of list.getEntries()) w.shifted += (e as unknown as { value: number }).value;
			}).observe({ type: 'layout-shift' });
		});
	await page.waitForTimeout(6000);
	expect(await built(page)).toBeGreaterThan(first);
	expect(await where()).toEqual(placed);
	if (browserName === 'chromium')
		expect(
			await page.evaluate(() => (window as unknown as { shifted: number }).shifted)
		).toBeLessThan(0.001);
});

/** the stream as it would tell of a machine cut off in the middle of its job */
async function cutOff(page: Page, base: string, name: string) {
	const abort = new AbortController();
	const res = await fetch(`${base}/api/stream`, { signal: abort.signal });
	let text = '';
	for await (const part of res.body!.pipeThrough(new TextDecoderStream())) {
		text += part;
		if (text.includes('\n\n')) break;
	}
	abort.abort();
	const snapshot = JSON.parse(/^data: (.*)$/m.exec(text)![1]);
	const lab = snapshot.machines.find((m: { host: string }) => m.host === name);
	const reason = { kind: 'failed', detail: 'connection reset' };
	lab.link = { kind: 'unreachable', since: snapshot.now - 120_000, reason };
	const body = `data: ${JSON.stringify(snapshot)}\n\n`;
	await page.route('**/api/stream', (r) => r.fulfill({ contentType: 'text/event-stream', body }));
}

test('a job on a machine out of reach claims no progress', async ({ open, page, fleet }) => {
	await fleet.seek(10);
	await cutOff(page, fleet.base, 'lab');
	await open('/machines/lab/jobs/61', 10, 1);
	const state = page.locator('header .state').first();
	await expect(state).toHaveText('lost touch with lab 2 min ago');
	const time = page.locator('header .mini b, .took').first();
	const stood = (await time.count()) ? await time.textContent() : null;
	await page.waitForTimeout(2500);
	if (stood !== null) await expect(time).toHaveText(stood);
	await expect(page.locator('[data-act]')).toHaveCount(0);

	await page.goto(`${fleet.base}/`);
	await expect(page.locator('.dial .mid').first()).not.toContainText(/ left|building \d/);
});

test('a finished job joins the ones before it and the next one starts', async ({ open }) => {
	// #61 verifies until 35.55 s, then #62, queued behind it, starts at 37.5 s
	const page = await open('/machines/lab', 34.5, 1);
	await expect(page.getByRole('heading', { name: 'job 61' })).toBeVisible();
	const newest = page.locator('.jobs li').first();
	await expect(newest.locator('a')).toHaveAttribute('href', '/machines/lab/jobs/61', {
		timeout: 5000
	});
	await expect(newest).toContainText('done in');
	await expect(page.getByRole('heading', { name: 'job 62' })).toBeVisible();
	await expect(page.locator('.state').first()).toContainText(/preparing|fetching/);
});

test('a machine that wakes catches up', async ({ open }) => {
	// laptop-mac wakes at 67 s and catches up with #37
	const page = await open('/machines/laptop-mac', 65.5, 1);
	const state = page.locator('.state').first();
	await expect(state).toContainText('asleep');
	await expect(state).toContainText(/starting its job|preparing|fetching/, { timeout: 5000 });
	await expect(page.getByRole('heading', { name: 'job 37' })).toBeVisible({ timeout: 5000 });
});

test('a commit is told by its subject, and its hash beside it', async ({ open }) => {
	const page = await open('/deployments/2d2eef4459f7ebbf', 95);
	await expect(page.locator('main h1')).toHaveText('macs: ghostty for a terminal');
	await expect(page.locator('main')).toContainText('main 2cbe6da');
});

test.describe('with reduced motion', () => {
	test.use({ reducedMotion: 'reduce' });

	test('updates start no animation', async ({ open }) => {
		const page = await open('/machines/lab', 34.5, 1);
		await expect(page.locator('.jobs li a').first()).toHaveAttribute(
			'href',
			'/machines/lab/jobs/61',
			{ timeout: 5000 }
		);
		const lasting = await page.evaluate(() =>
			document
				.getAnimations()
				.filter(
					(a) => Number(a.effect?.getComputedTiming().duration) > 1 && a.playState === 'running'
				)
				.map((a) => (a as CSSAnimation).animationName ?? a.constructor.name)
		);
		expect(lasting).toEqual([]);
	});
});

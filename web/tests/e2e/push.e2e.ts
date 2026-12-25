import { readFileSync } from 'node:fs';
import type { Page } from '@playwright/test';
import { Fixture, expect, test } from './fleet.ts';

/** a deploy's summary exactly as `coeus deploy` sends it, pinned by the sender's own test */
const SENT = readFileSync(new URL('../../../contract/push.json', import.meta.url), 'utf8').trim();
const ORDER = '9f3c0a1b2c3d4e5f';

/** the service worker's own scope, and the notifications it had up after its last push */
type Worker = EventTarget & {
	registration: ServiceWorkerRegistration;
	shown: Promise<Notification[]>;
};

// Playwright runs service workers in Chromium alone, and only Chromium's DevTools protocol
// delivers a push. The headless shell denies every notification, so these run in Chromium
// itself, headless.
test.skip(({ browserName }) => browserName !== 'chromium');
test.use({ serviceWorkers: 'allow', channel: 'chromium' });

test.describe('notifications', () => {
	let fixture: Fixture;
	test.beforeEach(async () => (fixture = await Fixture.start()));
	test.afterEach(() => fixture.stop());

	/** the app open on the fleet, its service worker in charge, allowed to notify */
	async function installed(page: Page) {
		await page.context().grantPermissions(['notifications'], { origin: fixture.base });
		await page.goto(fixture.base + '/');
		await page.evaluate(() => navigator.serviceWorker.ready.then(() => undefined));
		await expect(page.locator('main h1').first()).toBeVisible();
	}

	/**
	 * Delivers `data` to the service worker as the push service would, and answers with the
	 * notifications that are up once the worker has shown its own. The worker reads them right
	 * then, since macOS soon takes down what a browser without a window shows.
	 */
	async function deliver(page: Page, data: string) {
		const [worker] = page.context().serviceWorkers();
		await worker.evaluate(() => {
			const sw = self as unknown as Worker;
			const show = sw.registration.showNotification.bind(sw.registration);
			sw.shown = new Promise((ok, fail) => {
				sw.registration.showNotification = (...args) =>
					show(...args).then(() => sw.registration.getNotifications().then(ok), fail);
			});
		});
		const cdp = await page.context().newCDPSession(page);
		const registration = new Promise<string>((ok) =>
			cdp.on('ServiceWorker.workerRegistrationUpdated', ({ registrations }) => {
				const mine = registrations.find((r) => r.scopeURL === `${fixture.base}/` && !r.isDeleted);
				if (mine) ok(mine.registrationId);
			})
		);
		await cdp.send('ServiceWorker.enable');
		await cdp.send('ServiceWorker.deliverPushMessage', {
			origin: fixture.base,
			registrationId: await registration,
			data
		});
		return worker.evaluate(async () =>
			(await (self as unknown as Worker).shown).map((n) => ({
				title: n.title,
				body: n.body,
				tag: n.tag,
				data: n.data
			}))
		);
	}

	/** what the fleet sends, its links on the fixture's origin rather than the fleet's */
	const sent = () => SENT.replaceAll('https://coeus.example.com', fixture.base);

	test("a deploy's summary shows as the fleet sent it, its link a path of the app", async ({
		page
	}) => {
		await installed(page);
		expect(await deliver(page, sent())).toEqual([
			{
				title: 'Deployed caf4e2b · 2 of 3',
				body: 'chore(flake): bump nixpkgs\n2 switched in 6m40s\npending: laptop-mac (asleep)',
				tag: 'deploy/switch/caf4e2b9a1d6',
				data: { navigate: `/deployments/${ORDER}` }
			}
		]);
	});

	test('a push it cannot read still shows a notification, so the permission stays', async ({
		page
	}) => {
		await installed(page);
		expect(await deliver(page, 'not a declarative message')).toEqual([
			{ title: 'coeus', body: '', tag: '', data: { navigate: '/' } }
		]);
	});

	test('a tap takes the open window to the screen the notification names', async ({ page }) => {
		await installed(page);
		expect(await deliver(page, sent())).toHaveLength(1);
		const [worker] = page.context().serviceWorkers();
		// a tap is the browser's to make, so the worker hears one it did not make; the window
		// is told where to go before the handler asks the event to wait
		await worker.evaluate(async () => {
			type Click = new (type: string, init: { notification: Notification }) => Event;
			const sw = self as unknown as Worker;
			const [notification] = await sw.shown;
			const NotificationEvent = (globalThis as unknown as { NotificationEvent: Click })
				.NotificationEvent;
			try {
				sw.dispatchEvent(new NotificationEvent('notificationclick', { notification }));
			} catch {}
		});
		await expect(page).toHaveURL(`${fixture.base}/deployments/${ORDER}`);
		// the simulated fleet never ran this one
		await expect(page.locator('main')).toContainText('No machine remembers this one.');
		await expect
			.poll(() =>
				worker.evaluate(() => (self as unknown as Worker).registration.getNotifications())
			)
			.toHaveLength(0);
	});
});

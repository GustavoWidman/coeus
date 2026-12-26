import type { Page } from '@playwright/test';
import { stubAccess } from '../matrix/access.ts';
import { expect, test } from './fleet.ts';

// a fleet that asks its readers to sign in, as a serving host does; the fixture signs in
// whoever asks on its own address, which stands in for the tailnet listener
test.use({ signin: true });

interface Stored {
	keys: CryptoKeyPair;
	session: { token: string; iat: number } | null;
}

/** what the device keeps in IndexedDB, or rewrites it with `iat` moved back */
const device = (page: Page, rewind = 0) =>
	page.evaluate(async (rewind) => {
		const db = await new Promise<IDBDatabase>((ok) => {
			const r = indexedDB.open('coeus-device', 1);
			r.onsuccess = () => ok(r.result);
		});
		const store = (mode: IDBTransactionMode) =>
			db.transaction('coeus-device', mode).objectStore('coeus-device');
		const stored = await new Promise<Stored>((ok) => {
			const r = store('readonly').get('this');
			r.onsuccess = () => ok(r.result);
		});
		if (rewind && stored.session) {
			stored.session.iat -= rewind;
			await new Promise((ok) => (store('readwrite').put(stored, 'this').onsuccess = ok));
		}
		return {
			extractable: stored.keys.privateKey.extractable,
			token: stored.session?.token ?? null,
			iat: stored.session?.iat ?? null
		};
	}, rewind);

const fleetShown = (page: Page) =>
	expect(page.getByRole('group', { name: 'the fleet' })).toBeVisible();

async function signIn(page: Page, base: string) {
	await page.goto(base + '/');
	await expect(page).toHaveURL(/\/signin$/);
	await expect(page.locator('h1')).toHaveText('Signed in');
}

test('a device without a session signs itself in on the tailnet, then opens the fleet', async ({
	page,
	fleet
}) => {
	await signIn(page, fleet.base);
	await expect(page.locator('.facts')).toContainText('gustavo');
	const stored = await device(page);
	expect(stored.extractable).toBe(false);
	expect(stored.token).toMatch(/^v1\./);
	await page.getByRole('button', { name: 'open the fleet' }).click();
	await expect(page).toHaveURL(/\/$/);
	await fleetShown(page);
});

test('a browser that keeps the page off the tailnet is named, and signs in once it allows it', async ({
	page,
	fleet
}) => {
	await page.addInitScript(stubAccess, 'denied' as const);
	await page.route('**/auth/ping', (r) => r.abort('connectionrefused'));
	await page.goto(fleet.base + '/signin');
	await expect(page.locator('h1')).toHaveText('Let coeus reach your tailnet');
	await expect(page.getByRole('status')).toHaveText('local network access is blocked');
	await page.unroute('**/auth/ping');
	await page.evaluate(() => setAccess('granted'));
	await expect(page.locator('h1')).toHaveText('Signed in');
});

test("a signed-in device reads a job's log and what a deployment changed", async ({
	page,
	fleet
}) => {
	await signIn(page, fleet.base);
	await fleet.seek(10);
	await page.goto(fleet.base + '/machines/lab/jobs/61');
	await expect(page.locator('.log .line').first()).toBeAttached();
	await page.goto(fleet.base + '/deployments/2d2eef4459f7ebbf');
	await expect(page.getByRole('heading', { name: 'packages' })).toBeVisible();
});

test('a session past a day old renews itself unseen', async ({ page, fleet }) => {
	await signIn(page, fleet.base);
	await page.getByRole('button', { name: 'open the fleet' }).click();
	await fleetShown(page);
	const before = await device(page, 25 * 60 * 60 * 1000);
	const renewed = page.waitForRequest((r) => r.url().endsWith('/auth/session'));
	await page.reload();
	await renewed;
	await expect.poll(async () => (await device(page)).token).not.toBe(before.token);
	expect((await device(page)).iat).toBeGreaterThan(before.iat!);
	await expect(page).toHaveURL(/\/$/);
	await fleetShown(page);
});

test('a session the server stops taking ends on the sign-in page', async ({ page, fleet }) => {
	// signed in before the fleet's screens first load, so their stream starts with the session
	await page.goto(fleet.base + '/signin');
	await expect(page.locator('h1')).toHaveText('Signed in');
	await page.route('**/auth/ping', (r) => r.abort('connectionrefused'));
	await page.route('**/api/stream', (r) => r.fulfill({ status: 401, body: '' }));
	await page.getByRole('button', { name: 'open the fleet' }).click();
	await expect(page).toHaveURL(/\/signin$/);
	await expect(page.locator('h1')).toHaveText('Your session ended');
	await expect(page.getByRole('status')).toContainText('not on the tailnet yet');
});

/** the stream closes while the page hides and is asked for anew as it shows */
const lookAway = (page: Page) =>
	page.evaluate(() => {
		const hide = (hidden: boolean) => {
			Object.defineProperty(document, 'hidden', { value: hidden, configurable: true });
			document.dispatchEvent(new Event('visibilitychange'));
		};
		hide(true);
		setTimeout(() => hide(false), 100);
	});

test('without a session there is no way back to the screens it opened', async ({ page, fleet }) => {
	const ended = page.getByRole('heading', { name: 'Your session ended' });
	await signIn(page, fleet.base);
	await page.getByRole('button', { name: 'open the fleet' }).click();
	await fleetShown(page);
	await page.locator('a[href="/deployments"]').first().click();
	await expect(page).toHaveURL(/\/deployments$/);
	await page.route('**/auth/ping', (r) => r.abort('connectionrefused'));
	await page.route('**/api/stream', (r) => r.fulfill({ status: 401, body: '' }));
	await lookAway(page);
	await expect(ended).toBeVisible();
	await page.evaluate(() => history.back());
	await page.waitForTimeout(500);
	await expect(page).toHaveURL(/\/signin$/);
	await expect(ended).toBeVisible();
	await page.unroute('**/auth/ping');
	await page.unroute('**/api/stream');
	await expect(page.locator('h1')).toHaveText('Signed in', { timeout: 10_000 });
	await page.getByRole('button', { name: 'open the fleet' }).click();
	await fleetShown(page);
});

test('a window goes on with the session another one has renewed', async ({ page, fleet }) => {
	await signIn(page, fleet.base);
	await page.getByRole('button', { name: 'open the fleet' }).click();
	await fleetShown(page);
	const [old, renewed] = await page.evaluate(async () => {
		const db = await new Promise<IDBDatabase>((ok) => {
			const r = indexedDB.open('coeus-device', 1);
			r.onsuccess = () => ok(r.result);
		});
		const store = () => db.transaction('coeus-device', 'readwrite').objectStore('coeus-device');
		const stored = await new Promise<Stored>((ok) => {
			const r = store().get('this');
			r.onsuccess = () => ok(r.result);
		});
		const old = stored.session!.token;
		stored.session!.iat += 1000;
		stored.session!.token = 'v1.renewed.elsewhere';
		await new Promise((ok) => (store().put(stored, 'this').onsuccess = ok));
		return [old, stored.session!.token];
	});
	const asked: string[] = [];
	await page.route('**/api/stream', (r) => {
		asked.push(r.request().headers().authorization);
		return r.fulfill({ status: asked.length === 1 ? 401 : 503, body: '' });
	});
	await lookAway(page);
	await expect.poll(() => asked.slice(0, 2)).toEqual([`Coeus ${old}`, `Coeus ${renewed}`]);
	await fleetShown(page);
});

test('a device the tailnet policy keeps out is told so, and asks again only when told to', async ({
	page,
	fleet
}) => {
	let asked = 0;
	await page.route('**/auth/session', (r) => {
		asked++;
		return r.fulfill({ status: 403, body: 'the tailnet policy grants no access' });
	});
	await page.goto(fleet.base + '/signin');
	await expect(page.locator('h1')).toHaveText('This device may not sign in');
	await expect(page.getByRole('status')).toContainText('the tailnet policy grants no access');
	await page.waitForTimeout(3500);
	expect(asked).toBe(1);
	await page.getByRole('button', { name: 'try again' }).click();
	await expect.poll(() => asked).toBe(2);
});

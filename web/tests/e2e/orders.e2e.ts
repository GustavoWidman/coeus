import type { Page } from '@playwright/test';
import { expect, test } from './fleet.ts';

const CONTROL = '**/control**';
/** the last thing asked of the fleet, as it was sent */
const ordered = (page: Page) =>
	page.waitForRequest((r) => r.method() === 'POST' && r.url().includes('/control'));
const act = (page: Page, name: string) => page.locator(`[data-act="${name}"]`);

async function press(page: Page, name: string, ms: number) {
	const button = act(page, name);
	await button.scrollIntoViewIfNeeded();
	const box = (await button.boundingBox())!;
	await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
	await page.mouse.down();
	await page.waitForTimeout(ms);
	await page.mouse.up();
}

// what one test orders, the next must not find
test.afterEach(({ fleet }) => fleet.seek(0));

test('it deploys to the machines picked and shows them at it', async ({ open }) => {
	const page = await open('/', 70, 1);
	await page.getByRole('button', { name: 'deploy', exact: true }).first().click();
	const sheet = page.getByRole('dialog', { name: 'deploy' });
	await sheet.getByRole('button', { name: 'none' }).click();
	await expect(sheet.getByRole('button', { name: 'pick a machine' })).toBeDisabled();
	await sheet.locator('fieldset label', { hasText: 'altar' }).click();
	const sent = ordered(page);
	await sheet.getByRole('button', { name: 'deploy to altar' }).click();
	expect((await sent).postDataJSON()).toMatchObject({
		kind: 'deploy',
		hosts: ['altar'],
		action: 'switch',
		source: { kind: 'ref', git_ref: 'deployed' }
	});
	await expect(page).toHaveURL(/\/deployments\/[0-9a-f]{16}$/);
	await expect(sheet).toHaveCount(0);
	await expect(page.getByRole('status').last()).toContainText(/on altar/);
	await expect(page.locator('main')).toContainText('altar');
	await expect(page.locator('main')).toContainText(/fetching|evaluating|building|done/);
});

test('an order that went nowhere says why where it was given', async ({ open }) => {
	const page = await open('/machines/altar', 70);
	await page.route(CONTROL, (r) => r.fulfill({ status: 503, body: 'no machine answers' }));
	await page.getByRole('button', { name: 'deploy to altar' }).first().click();
	const sheet = page.getByRole('dialog', { name: 'deploy' });
	await sheet.getByRole('button', { name: 'deploy to altar' }).click();
	await expect(sheet.getByRole('alert')).toHaveText('Not sent: no machine answers.');
	await expect(sheet.getByRole('alert')).toBeInViewport();

	// the sheet keeps what was picked, and the second try is the same order
	const first = act(page, (await sheet.locator('[data-act]').getAttribute('data-act'))!);
	await page.unroute(CONTROL);
	const sent = ordered(page);
	await expect(first).toHaveText(/deploy to altar/);
	await expect(first).toHaveAttribute('aria-disabled', 'false', { timeout: 5000 });
	await first.click();
	const { order } = (await sent).postDataJSON() as { order: string };
	await expect(page).toHaveURL(new RegExp(`/deployments/${order}$`));
});

test('an order for something else is another order', async ({ open }) => {
	const page = await open('/machines/altar', 70);
	await page.route(CONTROL, (r) => r.fulfill({ status: 503, body: 'no machine answers' }));
	await page.getByRole('button', { name: 'deploy to altar' }).first().click();
	const sheet = page.getByRole('dialog', { name: 'deploy' });
	const first = await sheet.locator('[data-act]').getAttribute('data-act');
	await sheet.getByRole('button', { name: 'deploy to altar' }).click();
	await expect(sheet.getByRole('alert')).not.toBeEmpty();
	await sheet.getByRole('radio', { name: 'next boot' }).click();
	await expect(sheet.locator('[data-act]')).not.toHaveAttribute('data-act', first!);
});

test('a sheet put away while its order is out leaves the screen alone', async ({ open }) => {
	const page = await open('/machines/altar', 70);
	let answer = () => {};
	const held = new Promise<void>((ok) => (answer = ok));
	await page.route(CONTROL, async (r) => {
		await held;
		await r.fulfill({
			json: {
				results: [
					{ host: 'altar', outcome: { kind: 'started', job: 91 } },
					{ host: 'lab', outcome: { kind: 'refused', detail: 'it is told to refuse' } }
				]
			}
		});
	});
	await page.getByRole('button', { name: 'deploy to altar' }).first().click();
	const sheet = page.getByRole('dialog', { name: 'deploy' });
	const sent = ordered(page);
	await sheet.getByRole('button', { name: 'deploy to altar' }).click();
	await sent;
	await sheet.getByRole('button', { name: 'close' }).click();
	await expect(sheet).toHaveCount(0);
	answer();
	// not every machine took it, which is not what done looks like
	const toast = page.locator('.toast');
	await expect(toast).toHaveText('Ordered on 1 of 2. lab refused: it is told to refuse');
	await expect(page).toHaveURL(/\/machines\/altar$/);
});

test('a server that did not say whether it takes orders is asked again', async ({ open, page }) => {
	await page.route('**/api/hello', (r) => r.abort());
	await page.route('**/api/stream', (r) => r.abort());
	await open('/', 70);
	await page.waitForTimeout(600);
	await page.unroute('**/api/hello');
	await page.unroute('**/api/stream');
	await expect(page.getByRole('button', { name: 'deploy', exact: true }).first()).toBeVisible({
		timeout: 10_000
	});
});

test('what cannot be taken back has to be held', async ({ open }) => {
	const page = await open('/machines/oracle-1', 70, 1);
	let orders = 0;
	page.on('request', (r) => void (r.url().includes('/control') && orders++));
	await press(page, 'reboot oracle-1', 80);
	await expect(act(page, 'reboot oracle-1').getByText('keep holding').first()).toBeVisible();
	await press(page, 'reboot oracle-1', 500);
	await page.waitForTimeout(700);
	expect(orders).toBe(0);

	await press(page, 'reboot oracle-1', 1100);
	await expect(page.getByRole('status').last()).toContainText('oracle-1 is rebooting');
	expect(orders).toBe(1);
	await expect(page.locator('.state').first()).toContainText('rebooting');
});

// a screen reader presses with a pointer that has no size, and its click counts one tap or none
for (const detail of [0, 1])
	test(`a screen reader confirms by pressing twice, click ${detail}`, async ({ open }) => {
		const page = await open('/machines/oracle-1', 70, 1);
		let orders = 0;
		page.on('request', (r) => void (r.url().includes('/control') && orders++));
		const button = act(page, 'reboot oracle-1');
		const pressed = () =>
			button.evaluate((el, detail) => {
				const how = { bubbles: true, cancelable: true, button: 0, width: 0, height: 0 };
				el.setPointerCapture = () => {};
				el.dispatchEvent(new PointerEvent('pointerdown', how));
				el.dispatchEvent(new PointerEvent('pointerup', how));
				el.dispatchEvent(new MouseEvent('click', { ...how, detail }));
			}, detail);
		await pressed();
		await page.waitForTimeout(1200);
		expect(orders).toBe(0);
		await pressed();
		await expect(page.getByRole('status').last()).toContainText('oracle-1 is rebooting');
		expect(orders).toBe(1);
	});

test('a job that runs is cancelled', async ({ open }) => {
	const page = await open('/machines/lab/jobs/61', 10, 1);
	const sent = ordered(page);
	await press(page, 'cancel lab 61', 1100);
	expect((await sent).postDataJSON()).toEqual({ kind: 'cancel', host: 'lab', job: 61 });
	await expect(page.locator('.state').first()).toContainText('cancelled', { timeout: 10_000 });
});

test('a job that failed is tried again as it was', async ({ open }) => {
	const page = await open('/machines/desktop-nixos/jobs/88', 70, 1);
	const sent = ordered(page);
	await page.getByRole('button', { name: 'retry on desktop-nixos' }).click();
	expect((await sent).postDataJSON()).toMatchObject({
		kind: 'deploy',
		hosts: ['desktop-nixos'],
		source: { kind: 'commit' }
	});
	await expect(page.getByRole('link', { name: /trying again/ })).toBeVisible({ timeout: 10_000 });
});

test('a machine goes back to what it ran before', async ({ open }) => {
	const page = await open('/machines/oracle-2', 70, 1);
	const back = page.locator('[data-act^="roll back"]').first();
	await expect(back).toBeAttached();
	const name = (await back.getAttribute('data-act'))!;
	const sent = ordered(page);
	await press(page, name, 1100);
	expect((await sent).postDataJSON()).toMatchObject({
		hosts: ['oracle-2'],
		action: 'switch',
		source: { kind: 'generation' }
	});
	await expect(page.locator('.state').first()).toContainText(/activating|verifying|preparing/);
});

test('a machine is frozen for a while and thawed', async ({ open }) => {
	const page = await open('/machines/altar', 70, 1);
	await page.getByRole('button', { name: 'freeze altar' }).click();
	const dialog = page.getByRole('dialog', { name: 'freeze altar' });
	await dialog.getByRole('radio', { name: '12 h' }).click();
	await dialog.getByRole('textbox', { name: 'why' }).fill('benchmarks');
	const froze = ordered(page);
	await dialog.getByRole('button', { name: 'freeze altar' }).click();
	expect((await froze).postDataJSON()).toEqual({
		kind: 'freeze',
		host: 'altar',
		minutes: 720,
		reason: 'benchmarks'
	});
	await expect(dialog).toHaveCount(0);
	await expect(page.locator('.state').first()).toContainText('frozen for another 12 h');
	await expect(page.locator('header .why')).toContainText(/froze it until .*: benchmarks$/);
	await expect(page.getByRole('button', { name: /deploy to altar/ })).toHaveCount(0);
	await expect(act(page, 'reboot altar')).toBeDisabled();

	const thawed = ordered(page);
	await press(page, 'thaw altar', 1100);
	expect((await thawed).postDataJSON()).toEqual({ kind: 'thaw', host: 'altar' });
	await expect(page.getByRole('status').last()).toContainText('altar takes deployments again');
	await expect(page.getByRole('button', { name: /deploy to altar/ })).toBeVisible();
	await expect(act(page, 'thaw altar')).toHaveCount(0);
});

test('a frozen machine is left out of what is deployed', async ({ open }) => {
	const page = await open('/machines/altar', 70, 1);
	await page.getByRole('button', { name: 'freeze altar' }).click();
	const dialog = page.getByRole('dialog', { name: 'freeze altar' });
	await dialog.getByRole('button', { name: 'freeze altar' }).click();
	await expect(page.locator('.state').first()).toContainText('frozen');
	await page.locator('nav:visible a[href="/"]').last().click();
	await page.getByRole('button', { name: 'deploy', exact: true }).first().click();
	const sheet = page.getByRole('dialog', { name: 'deploy' });
	const altar = sheet.locator('fieldset label', { hasText: 'altar' });
	await expect(altar).toContainText('frozen, catches up later');
	await expect(altar.getByRole('checkbox')).toBeDisabled();
	await expect(altar.getByRole('checkbox')).not.toBeChecked();
	await expect(sheet.getByRole('button', { name: 'deploy to 5 machines' })).toBeEnabled();
});

test('a fleet that takes no orders offers none', async ({ open, page }) => {
	await page.route('**/api/hello', async (r) => {
		const res = await r.fetch();
		await r.fulfill({ response: res, json: { ...(await res.json()), control: false } });
	});
	await open('/machines/oracle-1', 70);
	await expect(page.locator('main h1').first()).toHaveText('oracle-1');
	await expect(page.locator('[data-act]')).toHaveCount(0);
	await expect(page.getByRole('button', { name: /deploy/ })).toHaveCount(0);
});

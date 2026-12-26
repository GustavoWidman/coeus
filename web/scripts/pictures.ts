/**
 * Takes the readme's pictures: the fleet on a desktop, and three screens of a phone, in light
 * and in dark, halfway through the simulated fleet's rollout. They never show a real fleet.
 * Draws social.png too, the card a link to the repository shows, which GitHub only takes by
 * hand, in the repository's settings.
 *
 *   bun scripts/pictures.ts           (writes ../docs, with `COEUS_BIN` and `COEUS_WEB_DIR`)
 */
import { writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { chromium, type BrowserContextOptions } from '@playwright/test';
import { BUILD, Fixture } from '../tests/e2e/fleet.ts';

/** seconds into the fixture's story: lab is halfway through its build and desktop-nixos failed */
const MOMENT = 14;
const ROLLOUT = '/deployments/2d2eef4459f7ebbf';
const JOB = '/machines/lab/jobs/61';

const docs = resolve(import.meta.dirname, '../../docs');
const place = { timezoneId: 'America/Sao_Paulo', locale: 'en-US' };

const fleet = await Fixture.start(false, process.env.COEUS_WEB_DIR ?? BUILD);
const browser = await chromium.launch();

/** `paths` as one signed-in device sees them, once their type and motion settled */
async function screens(device: BrowserContextOptions, paths: string[]): Promise<Buffer[]> {
	const context = await browser.newContext({ ...place, ...device });
	const page = await context.newPage();
	await page.clock.setFixedTime(await fleet.seek(MOMENT));
	const shots: Buffer[] = [];
	for (const path of paths) {
		await page.goto(fleet.base + path);
		await page.waitForTimeout(1500);
		if (path === JOB) {
			// down to where its log is
			await page.evaluate(() => scrollTo({ top: 1e5 }));
			await page.waitForTimeout(1000);
		}
		shots.push(await page.screenshot());
	}
	await context.close();
	return shots;
}

/** the screens beside each other, with round corners, as `docs/<name>.webp` */
async function save(name: string, shots: Buffer[], width: number, radius: number, line: string) {
	const gap = 28;
	const page = await browser.newPage({
		viewport: { width: shots.length * (width + gap) - gap, height: 100 },
		deviceScaleFactor: 1.5
	});
	const style = `width:${width}px;box-sizing:border-box;border:1px solid ${line};border-radius:${radius}px`;
	const images = shots.map(
		(png) => `<img style="${style}" src="data:image/png;base64,${png.toString('base64')}">`
	);
	await page.setContent(
		`<body style="margin:0;background:none;display:flex;align-items:start;gap:${gap}px">${images.join('')}`
	);
	await page.evaluate(() => Promise.all([...document.images].map((image) => image.decode())));
	const png = await page.screenshot({ fullPage: true, omitBackground: true });
	const webp = await page.evaluate(
		async (data) => {
			const image = new Image();
			image.src = data;
			await image.decode();
			const canvas = document.createElement('canvas');
			canvas.width = image.width;
			canvas.height = image.height;
			canvas.getContext('2d')!.drawImage(image, 0, 0);
			return canvas.toDataURL('image/webp', 0.92).split(',')[1]!;
		},
		`data:image/png;base64,${png.toString('base64')}`
	);
	await writeFile(join(docs, `${name}.webp`), Buffer.from(webp, 'base64'));
	await page.close();
}

/** the fleet's dial beside the name, without the machines' names, too small to read on a card */
async function social() {
	const context = await browser.newContext({
		...place,
		colorScheme: 'dark',
		viewport: { width: 1280, height: 640 }
	});
	const page = await context.newPage();
	await page.clock.setFixedTime(await fleet.seek(MOMENT));
	await page.goto(fleet.base);
	await page.waitForTimeout(1500);
	await page.evaluate(() => {
		const dial = document.querySelector<HTMLElement>('.dial')!;
		const card = document.createElement('div');
		card.innerHTML = `
			<style>
				.card { position: fixed; inset: 0; display: flex; align-items: center; gap: 84px; padding: 0 60px 0 100px; background: var(--bg); color: var(--ink); font-family: var(--f); }
				.card .dial { flex: none; width: 460px; margin: 0; }
				.card .name { display: none; }
				.card .mark { width: 128px; }
				.card h1 { margin: 0 0 20px; font-size: 132px; font-weight: 600; line-height: 1; letter-spacing: -0.03em; }
				.card p { margin: 0; font-size: 36px; line-height: 1.36; color: var(--mute); }
				.card .words { margin-top: -28px; }
			</style>
			<div class="card"><div class="words"><h1>coeus</h1><p>a deployment daemon<br>for a nix fleet. you order,<br>the machines deploy themselves.</p></div></div>`;
		dial.querySelector('.mid')!.innerHTML = `
			<svg class="mark" viewBox="0 0 512 512"><circle cx="256" cy="256" r="198" fill="none" stroke="currentColor" stroke-width="73"/><circle cx="256" cy="256" r="57" fill="currentColor"/></svg>`;
		card.querySelector('.card')!.prepend(dial);
		document.body.replaceChildren(card);
	});
	await page.waitForTimeout(300);
	await page.screenshot({ path: join(docs, 'social.png') });
	await context.close();
}

try {
	await social();
	for (const colorScheme of ['light', 'dark'] as const) {
		const line = colorScheme === 'light' ? '#0002' : '#fff3';
		const desktop = { colorScheme, viewport: { width: 1360, height: 976 }, deviceScaleFactor: 2 };
		await save(`dashboard-${colorScheme}`, await screens(desktop, ['/']), 1360, 12, line);
		const phone = {
			colorScheme,
			viewport: { width: 390, height: 844 },
			deviceScaleFactor: 3,
			isMobile: true,
			hasTouch: true
		};
		await save(`phone-${colorScheme}`, await screens(phone, ['/', JOB, ROLLOUT]), 390, 28, line);
	}
} finally {
	await browser.close();
	fleet.stop();
}

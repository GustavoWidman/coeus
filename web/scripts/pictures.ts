/**
 * Takes the readme's pictures: the fleet on a desktop, and three screens of a phone, in light
 * and in dark, halfway through the simulated fleet's rollout. They never show a real fleet.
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

try {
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

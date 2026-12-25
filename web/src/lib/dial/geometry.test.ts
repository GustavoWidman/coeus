import { describe, expect, test } from 'vitest';
import { PHASES, TYPICAL } from '#lib/derive/job.ts';
import { place, scale, sector, share, whole, type Ring } from './geometry.ts';

const weights = PHASES.map((p) => TYPICAL[p]);
/** how many ticks a ring draws in a tint */
const count = (ring: Ring, tint: string) =>
	[...ring.marks, ...(ring.fresh ? [ring.fresh] : [])]
		.filter((m) => m.tint === tint)
		.reduce((n, m) => n + m.d.split('M').length - 1, 0);

test('ticks are shared by weight, one each at least, and none are lost', () => {
	expect(share(27, weights).reduce((a, b) => a + b, 0)).toBe(27);
	expect(Math.min(...share(27, weights))).toBe(1);
	expect(share(10, [1, 1])).toEqual([5, 5]);
});

describe('a sector', () => {
	const of = (stand: Parameters<typeof sector>[3]) => sector(-28, 28, 27, stand, weights);

	test('lights with the job it draws', () => {
		const start = of({ state: 'running', phase: 'building', within: 0 });
		const half = of({ state: 'running', phase: 'building', within: 0.5 });
		expect(count(half, 'run')).toBeGreaterThan(count(start, 'run'));
		expect(count(half, 'run') + count(half, 'off')).toBe(27);
		expect(half.hand!.angle).toBeGreaterThan(start.hand!.angle);
	});

	test('stops where the job failed', () => {
		const got = of({ state: 'failed', phase: 'building', within: 0.9 });
		expect(got.hand).toMatchObject({ stopped: true, wrong: true, tint: 'bad' });
		expect(count(got, 'off')).toBeGreaterThan(0);
	});

	test('is whole when done, dots asleep, short ticks while it waits', () => {
		expect(count(of({ state: 'done' }), 'done')).toBe(27);
		expect(count(of({ state: 'asleep' }), 'sleep')).toBe(27);
		expect(count(of({ state: 'waiting' }), 'off')).toBe(27);
	});
});

describe('a job', () => {
	const placed = place(PHASES.map((phase) => ({ phase, weight: TYPICAL[phase] })));

	test('fills the ring once', () => {
		expect(placed[0].from).toBeGreaterThan(0);
		expect(placed.at(-1)!.to).toBeLessThanOrEqual(360);
		for (const [i, p] of placed.slice(1).entries()) expect(p.from).toBeGreaterThan(placed[i].to);
	});

	test('keeps the shortest phase visible', () => {
		const [first] = place([
			{ phase: 'preparing', weight: 1 },
			{ phase: 'building', weight: 100_000 }
		]);
		expect(first.to - first.from).toBe(2);
	});

	test('draws what is behind it in ink and the phase it is in in colour', () => {
		const ring = whole(placed, { state: 'running', phase: 'building', within: 0.4 });
		expect(count(ring, 'done')).toBeGreaterThan(0);
		expect(count(ring, 'run')).toBeGreaterThan(0);
		expect(count(ring, 'off')).toBeGreaterThan(0);
	});
});

test('a reading lights its share of the scale', () => {
	const { lit, all } = scale(0.5, 4, 69);
	expect(lit.split('M').length).toBe(all.split('M').length);
	expect(scale(0, 4, 69).lit).toBe('');
});

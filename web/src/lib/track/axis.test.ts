import { describe, expect, test } from 'vitest';
import { read, TYPICAL } from '#lib/derive/job.ts';
import { finished, job, phases, T } from '#lib/test/cards.ts';
import { along, marks, reach, round, segments } from './axis.ts';

const s = 1_000;

test('a moment outside the axis stands at its nearer end', () => {
	const axis = { from: 0, to: 200 };
	expect([-5, 50, 900].map((t) => along(axis, t))).toEqual([0, 25, 100]);
});

test('marks are few, even, and clear of the end', () => {
	expect(marks({ from: 0, to: 185 * s }, 7)).toEqual(
		[0, 30, 60, 90, 120, 150, 180].map((x) => x * s).slice(0, 6)
	);
	expect(marks({ from: 7, to: 7 + 540 * s }, 5).map((t) => t / 60_000)).toEqual([0, 2, 4, 6, 8]);
	expect(round(501 * s)).toBe(600 * s);
});

test('an axis grows by whole steps while a job runs, and fits it once it is over', () => {
	const length = reach();
	expect(length(500 * s, true)).toBe(600 * s);
	expect(length(580 * s, true)).toBe(600 * s);
	// an estimate that shrinks does not pull the end back
	expect(length(420 * s, true)).toBe(600 * s);
	expect(length(700 * s, true)).toBe(720 * s);
	expect(length(400 * s, false)).toBe(408 * s);
});

describe('segments', () => {
	test('a failed job ends in the phase that failed', () => {
		const failed = { kind: 'failed', phase: 'building', message: 'no' } as const;
		const j = finished(4, failed, T, { phases: phases(T - 50 * s, 1, 4, 35, 10) });
		const got = segments(j, null, TYPICAL, T);
		expect(got.map((x) => x.tone)).toEqual(['past', 'past', 'past', 'bad']);
		expect(got.at(-1)!.to - got[0].from).toBe(50 * s);
	});

	test('a running one goes on to where it should end', () => {
		const j = job({ phases: phases(T - 60 * s, 1, 4, 35), phase_started_at: T - 20 * s });
		const running = {
			...j,
			phases: [...j.phases, { phase: 'building' as const, started_at: T - 20 * s, ended_at: null }]
		};
		const got = segments(running, read(running, undefined, TYPICAL, T), TYPICAL, T);
		expect(got.map((x) => x.tone)).toEqual([
			'past',
			'past',
			'past',
			'run',
			'ahead',
			'ahead',
			'ahead'
		]);
		expect(got.slice(-3).map((x) => x.phase)).toEqual(['building', 'activating', 'verifying']);
	});

	test('a job of which only its times are known is one stretch', () => {
		const got = segments(finished(4, { kind: 'succeeded' }, T, { phases: [] }), null, TYPICAL, T);
		expect(got).toHaveLength(1);
		expect(got[0]).toMatchObject({ phase: null, tone: 'past', to: T });
	});
});

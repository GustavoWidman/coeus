import { describe, expect, test } from 'vitest';
import { ago, amount, clock, day, delta, moment, names, plain, share, span } from './format.ts';

const T = new Date(2026, 11, 25, 16, 7).getTime();
const min = 60_000;
const h = 60 * min;

test.each([
	[0, '0:00'],
	[38_400, '0:38'],
	[501_000, '8:21'],
	[3_849_000, '1:04:09'],
	[-5, '0:00']
])('clock %d', (ms, want) => expect(clock(ms)).toBe(want));

test.each([
	[1_000, '1 second'],
	[40_000, '40 seconds'],
	[3 * min, '3 min'],
	[11 * h, '11 h'],
	[60 * 24 * h, '60 days']
])('span %d', (ms, want) => expect(span(ms)).toBe(want));

describe('ago', () => {
	test.each([
		[10_000, 'just now'],
		[-10_000, 'just now'],
		[4 * min, '4 min ago'],
		[22 * h, '22 h ago'],
		[5 * 24 * h, '5 days ago'],
		[10 * 24 * h, '15 december']
	])('%d before now', (d, want) => expect(ago(T - d, T)).toBe(want));
});

test('a moment of another day says which', () => {
	expect(moment(T, T + min)).toBe('16:07');
	expect(moment(T - 22 * h, T)).toBe('yesterday at 18:07');
	expect(moment(T + 16 * h, T)).toBe('tomorrow at 08:07');
});

test('days are told by the calendar, not by hours passed', () => {
	expect(day(T - 16 * h, T)).toBe('today');
	expect(day(T - 17 * h, T)).toBe('yesterday');
	expect(day(T - 2 * 24 * h, T)).toBe('wednesday 23 december');
});

test('sizes carry a sign, a unit that fits, and no sign when nothing changed', () => {
	expect(delta(6.1 * 2 ** 20)).toBe('+6.1 MiB');
	expect(delta(-1.25 * 2 ** 30)).toBe('−1.3 GiB');
	expect(delta(300)).toBe('0.0 MiB');
	expect(amount(402 * 2 ** 20)).toBe('402 MiB');
	expect(amount(1500)).toBe('2 KiB');
	const store = '/nix/store/1q9xvk2l0000000000000000000000ab-';
	expect(plain(`builder for '${store}zfs-kernel-2.2.7.drv' failed`)).toBe(
		'builder for zfs-kernel-2.2.7 failed'
	);
	expect(plain(`${store}nixos-system-lab/bin/switch-to-configuration failed: 4`)).toBe(
		'switch-to-configuration failed: 4'
	);
});

test('a reading shares its whole’s unit', () => {
	expect(share(88e9, 128e9)).toEqual(['88', 'of 128 GB']);
	expect(share(2.91e12, 3.7e12)).toEqual(['2.9', 'of 3.7 TB']);
	expect(share(7.4e9, 16e9)).toEqual(['7.4', 'of 16 GB']);
});

test('names read as a sentence does', () => {
	expect(names([])).toBe('');
	expect(names(['lab'])).toBe('lab');
	expect(names(['lab', 'altar', 'mini'])).toBe('lab, altar and mini');
});

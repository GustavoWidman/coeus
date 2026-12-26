import { expect, test } from 'vitest';
import { wait } from './update.ts';

test('a page without all its files reloads at once, then ever less often', () => {
	expect([0, 1, 2, 3].map(wait)).toEqual([0, 500, 1000, 1500]);
	expect(wait(100)).toBe(30_000);
	expect(wait(Infinity)).toBe(30_000);
});

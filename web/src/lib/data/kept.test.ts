import { beforeEach, expect, test, vi } from 'vitest';
import { get } from './get.ts';
import { Pages } from './kept.svelte.ts';

vi.mock('./get.ts', () => ({ get: vi.fn(), why: String }));

/** what the server has, newest first, and the pages of three it answers with */
let held: number[] = [];
const asked = vi.mocked(get);

const down = (from: number, to: number) =>
	Array.from({ length: from - to + 1 }, (_, i) => from - i);
const pages = () =>
	new Pages<number, { items: number[]; more: boolean }>(
		(last) => `${last ?? Infinity}`,
		(data) => JSON.parse(data),
		(page) => page.items,
		(n) => n
	);

beforeEach(() => {
	asked.mockReset();
	asked.mockImplementation(async (path) => {
		const rest = held.filter((n) => n < Number(path));
		return { items: rest.slice(0, 3), more: rest.length > 3 } as never;
	});
});

test('what came between the stream and the pages is read, once the two no longer touch', async () => {
	held = down(10, 1);
	const read = pages();
	await read.next();
	expect(read.items).toEqual([10, 9, 8]);

	held = down(20, 1);
	await read.meet([20, 19]);
	expect(read.items).toEqual(down(20, 8));

	await read.next();
	expect(read.items).toEqual(down(20, 5));
});

test('nothing is asked for while the two touch, or before a page was read', async () => {
	held = down(10, 1);
	const read = pages();
	await read.meet([10, 9]);
	expect(asked).not.toHaveBeenCalled();

	await read.next();
	await read.meet([11, 10]);
	expect(asked).toHaveBeenCalledTimes(1);
});

test('a gap that could not be read leaves the pages as they were', async () => {
	held = down(10, 1);
	const read = pages();
	await read.next();
	asked.mockRejectedValueOnce(new Error('no machine answers'));
	await read.meet([20]);
	expect(read.items).toEqual([10, 9, 8]);
	expect(read.problem).toBeNull();
});

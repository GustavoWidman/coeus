import { describe, expect, test } from 'vitest';
import type { LogLine } from '#lib/wire/types.ts';
import { Listing, SHOW, type Shape } from './listing.ts';
import { breaks, rows, shown } from './text.ts';

const line = (text: string, more: Partial<LogLine> = {}): LogLine => ({
	at: 0,
	kind: 'note',
	text,
	from: null,
	detail: false,
	...more
});

const hash = 'z7h7badbzq9f9hhlir3p0jg67gwyiziq';

describe('text', () => {
	test('cuts the hash out of store paths and dims what stands for it', () => {
		const got = shown(`opened /nix/store/${hash}-go-1.23.4/bin`);
		expect(got.text).toBe('opened /nix/store/…-go-1.23.4/bin');
		expect(got.text.slice(...got.dim[0])).toBe('/nix/store/…-');
	});

	test('breaks at a space near the end of a row, and else where the row is full', () => {
		expect(breaks('short', 10)).toEqual([]);
		expect(breaks('0123456789', 10)).toEqual([]);
		expect(breaks('01234567 9abc', 10)).toEqual([9]);
		expect(breaks('0123456789abcdefghijk', 10)).toEqual([10, 18]);
	});

	test('no row is wider than its column, spaces at its end aside', () => {
		const text = 'error: attribute "services" at /etc/nixos/hosts/lab/default.nix:14:3 is missing';
		for (const cols of [8, 20, 33, 50, 200]) {
			const got = rows(shown(text), cols).map((r) => r.map((p) => p.text).join(''));
			expect(got.join('')).toBe(text);
			got.forEach((r, i) => expect(r.trimEnd().length).toBeLessThanOrEqual(i ? cols - 2 : cols));
		}
	});

	test('marks what a search finds, in any case, across the end of a row', () => {
		const got = rows(shown('aaaaaaaaERRORbb'), 10, 'error');
		expect(
			got
				.flat()
				.filter((p) => p.hit)
				.map((p) => p.text)
		).toEqual(['ER', 'ROR']);
	});
});

const shape: Shape = { cols: 20, row: 20, phase: 40, name: 16 };

const log = [
	line('preparing', { kind: 'phase' }),
	line('coeus 0.23.0 took the job'),
	line('building', { kind: 'phase' }),
	line('copying path go', { kind: 'fetch', detail: true }),
	line('started', { kind: 'build', from: 'go-1.23.4' }),
	line('compiling the runtime package', { kind: 'output', from: 'go-1.23.4' }),
	line('fatal: no space left', { kind: 'error', from: 'hugo-0.140' }),
	line('failed while building', { kind: 'failed' })
];

const list = (show = {}) => {
	const l = new Listing(shape, { ...SHOW, ...show });
	l.add(log);
	return l;
};

describe('Listing', () => {
	test('hides details, and shows those a search matches', () => {
		expect(list().shown).toEqual([0, 1, 2, 4, 5, 6, 7]);
		expect(list({ details: true }).shown).toHaveLength(8);
		const found = list({ query: 'GO' });
		expect(found.shown).toContain(3);
		expect(found.hits).toEqual([3]);
	});

	test('one package alone, and phases folded', () => {
		expect(list({ from: 'go-1.23.4' }).shown).toEqual([4, 5]);
		expect(list({ folded: new Set([2]) }).shown).toEqual([0, 1, 2]);
	});

	test('places every line by its rows, its heading and its builder', () => {
		const l = list();
		const tops = l.shown.map((_, i) => l.top(i));
		// phase 40, a note of two rows 40, phase 40, started 20 + a name 16, two rows 40, name + 1 row
		expect(tops).toEqual([0, 40, 80, 120, 156, 196, 232]);
		expect(l.height).toBe(232 + 40);
		for (const [i, top] of tops.entries()) {
			expect(l.at(top)).toBe(i);
			expect(l.at(top + 1)).toBe(i);
		}
		expect(l.at(1e9)).toBe(l.shown.length - 1);
	});

	test('lines that join later stand where they would have from the start', () => {
		const whole = list();
		const l = new Listing(shape);
		for (const one of log) l.add([one]);
		expect(l.shown).toEqual(whole.shown);
		expect(l.shown.map((_, i) => l.top(i))).toEqual(whole.shown.map((_, i) => whole.top(i)));
		expect(l.errors).toEqual([6, 7]);
	});

	test('a build that ends without a word is one line', () => {
		const builds = [
			line('started', { kind: 'build', from: 'unit-sshd' }),
			line('built in under a second', { kind: 'build', from: 'unit-sshd' }),
			line('started', { kind: 'build', from: 'unit-smartd' }),
			line('checking', { kind: 'output', from: 'unit-smartd' }),
			line('built in 2s', { kind: 'build', from: 'unit-smartd' })
		];
		for (const show of [{}, { details: true }, { query: 'started' }, { from: 'unit-sshd' }]) {
			const [whole, l] = [0, 1].map(() => new Listing(shape, { ...SHOW, ...show }));
			whole.add(builds);
			for (const one of builds) l.add([one]);
			expect(l.shown).toEqual(whole.shown);
			expect(l.height).toBe(whole.height);
			expect(l.hits).toEqual(whole.hits);
		}
		const l = new Listing(shape);
		l.add(builds);
		expect(l.shown).toEqual([1, 2, 3, 4]);
		l.set({ ...SHOW, details: true });
		expect(l.shown).toHaveLength(5);
	});

	test('what one program says went wrong counts once, however many lines it takes', () => {
		const l = new Listing(shape);
		l.add([
			line('error: builder failed', { kind: 'error' }),
			line('last 25 lines:', { kind: 'error' }),
			line('make: *** [all] Error 1', { kind: 'error', from: 'hugo-0.140' }),
			line('retrying'),
			line('error: builder failed', { kind: 'error' })
		]);
		expect(l.errors).toEqual([0, 2, 4]);
	});

	test('finds where a line stands, or would', () => {
		expect(list().placeOf(4)).toBe(3);
		expect(list().placeOf(3)).toBe(3);
		expect(list().placeOf(99)).toBe(7);
	});

	test('a new width moves lines only if it changes the shape', () => {
		const l = list();
		expect(l.reshape({ ...shape })).toBe(false);
		expect(l.reshape({ ...shape, cols: 200 })).toBe(true);
		expect(l.height).toBe(40 + 20 + 40 + 36 + 20 + 36 + 20);
	});
});

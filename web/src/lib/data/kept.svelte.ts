/**
 * What screens asked the server for, kept for as long as the app is open. A screen opened again
 * shows what it showed last at once and asks behind it, so going back never waits.
 */
import { get, Unanswered, why } from './get.ts';

/** how many answers of each kind stay */
const MOST = 60;

export class Kept<T> {
	value = $state.raw<T | null>(null);
	/** why the last question went unanswered; another failure is another object */
	problem = $state.raw<{ text: string; gone: boolean } | null>(null);
	private asking: Promise<void> | null = null;
	/** what was asked for may have changed since the question under way went out */
	private again = false;
	private at = -Infinity;

	constructor(
		private path: string,
		private parse: (data: string) => T,
		private learn?: (value: T) => void
	) {}

	/** asks, unless an answer is on its way or no older than `fresh` ms */
	load(fresh = 0): Promise<void> {
		if (this.asking) {
			this.again ||= !fresh;
			return this.asking;
		}
		if (this.value !== null && performance.now() - this.at < fresh) return Promise.resolve();
		return (this.asking = this.ask().finally(() => (this.asking = null)));
	}

	private async ask() {
		try {
			let value: T;
			do {
				this.again = false;
				value = await get(this.path, this.parse);
			} while (this.again);
			this.learn?.(value);
			this.at = performance.now();
			this.value = value;
			this.problem = null;
		} catch (error) {
			const gone = error instanceof Unanswered && error.status === 404;
			this.problem = { text: why(error), gone };
		}
	}
}

/** one [Kept] for each path, the ones used longest ago dropped */
export function keeper<A extends unknown[], T>(
	path: (...args: A) => string,
	parse: (data: string) => T,
	learn?: (value: T) => void
) {
	const all = new Map<string, Kept<T>>();
	return (...args: A): Kept<T> => {
		const at = path(...args);
		const known = all.get(at) ?? new Kept(at, parse, learn);
		all.delete(at);
		all.set(at, known);
		if (all.size > MOST) all.delete(all.keys().next().value!);
		return known;
	};
}

/**
 * A list read a page at a time from its newest end, which is what the stream carries too: what
 * the stream lets go of later is still in the list.
 */
export class Pages<T, P extends { more: boolean }> {
	items = $state.raw<T[]>([]);
	more = $state(true);
	loading = $state(false);
	problem = $state<string | null>(null);
	private meeting = false;

	constructor(
		private path: (last: T | undefined) => string,
		private parse: (data: string) => P,
		private take: (page: P) => T[],
		private key: (item: T) => unknown
	) {}

	async next() {
		if (this.loading || !this.more) return;
		this.loading = true;
		try {
			const page = await get(this.path(this.items.at(-1)), this.parse);
			this.items = [...this.items, ...this.take(page)];
			this.more = page.more;
			this.problem = null;
		} catch (error) {
			this.problem = why(error);
		} finally {
			this.loading = false;
		}
	}

	/**
	 * Reads what lies between what the stream carries and what was read, once so much has come
	 * since that the two no longer touch.
	 */
	async meet(carried: T[]) {
		const known = new Set(this.items.map(this.key));
		const touch = (list: T[]) => list.some((item) => known.has(this.key(item)));
		if (this.meeting || !known.size || !carried.length || touch(carried)) return;
		this.meeting = true;
		try {
			const read: T[] = [];
			for (;;) {
				const page = await get(this.path(read.at(-1)), this.parse);
				const items = this.take(page);
				read.push(...items);
				if (!items.length || !page.more || touch(items)) break;
			}
			const fresh = new Set(read.map(this.key));
			this.items = [...read, ...this.items.filter((item) => !fresh.has(this.key(item)))];
		} catch {
			// the next one the stream brings asks again
		} finally {
			this.meeting = false;
		}
	}
}

/**
 * What screens asked the server for, kept for as long as the app is open. A screen opened again
 * shows what it showed last at once and asks behind it, so going back never waits.
 */
import { get, why } from './get.ts';

/** how many answers of each kind stay */
const MOST = 60;

export class Kept<T> {
	value = $state.raw<T | null>(null);
	/** why the last question went unanswered */
	problem = $state<string | null>(null);
	private asking: Promise<void> | null = null;
	private at = -Infinity;

	constructor(
		private path: string,
		private parse: (data: string) => T,
		private learn?: (value: T) => void
	) {}

	/** asks, unless an answer is on its way or no older than `fresh` ms */
	load(fresh = 0): Promise<void> {
		if (this.asking) return this.asking;
		if (this.value !== null && performance.now() - this.at < fresh) return Promise.resolve();
		return (this.asking = this.ask().finally(() => (this.asking = null)));
	}

	private async ask() {
		try {
			const value = await get(this.path, this.parse);
			this.learn?.(value);
			this.at = performance.now();
			this.value = value;
			this.problem = null;
		} catch (error) {
			this.problem = why(error);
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

/** a list read from its newest end a page at a time */
export class Pages<T, P extends { more: boolean }> {
	items = $state.raw<T[]>([]);
	more = $state(true);
	loading = $state(false);
	problem = $state<string | null>(null);

	constructor(
		private path: (last: T | undefined) => string,
		private parse: (data: string) => P,
		private take: (page: P) => T[]
	) {}

	/** the page after the last item, or after `last` when nothing was read yet */
	async next(last?: T) {
		if (this.loading || !this.more) return;
		this.loading = true;
		try {
			const page = await get(this.path(this.items.at(-1) ?? last), this.parse);
			this.items = [...this.items, ...this.take(page)];
			this.more = page.more;
			this.problem = null;
		} catch (error) {
			this.problem = why(error);
		} finally {
			this.loading = false;
		}
	}
}

/**
 * A job's log as one screen reads it: what shows, where the page stands in it, and everything
 * that moves it there. The log is the last thing on its page and scrolls with it. Only the
 * lines near the window are in the page.
 */
import { tick } from 'svelte';
import type { Job } from '#lib/data/job.svelte.ts';
import { reduced } from '#lib/motion/reduced.ts';
import { mark } from '#lib/nav/router.svelte.ts';
import type { Ms } from '#lib/wire/types.ts';
import { Listing, SHOW, type Shape, type Show } from './listing.ts';

/** how far beyond the window lines are drawn, as a share of its height */
const BEYOND = 1;
/** the line at this share of the window's height is the one being read */
const EYE = 0.38;
/** a page this near its end is at it */
const NEAR = 32;
const GLIDE = 180;

/** how far the page can still scroll */
const left = () => document.documentElement.scrollHeight - innerHeight - scrollY;

/** the columns beside a line's text, in px: its number, its time, and what printed it */
export const COLUMNS = {
	phone: { row: 19, phase: 46, name: 24, beside: 44, from: 0 },
	desktop: { row: 20, phase: 40, name: 0, beside: 104, from: 196 }
};

export class View {
	/** counts changes of what is listed; what reads the listing reads this first */
	version = $state(0);
	/** the places drawn */
	first = $state(0);
	last = $state(0);
	show = $state.raw<Show>(SHOW);
	/** the match stood at, as its place among them */
	hit = $state(-1);
	/** the line picked, to copy it or point someone to it */
	picked = $state<number | null>(null);
	/** the line being read, and when it was printed */
	reading = $state(0);
	at = $state<Ms | null>(null);
	/** the page stays at the end as lines come */
	pinned = $state(false);
	/** the log has been scrolled to, so what moves it is of use */
	reached = $state(false);

	readonly listing = new Listing({ cols: 80, row: 20, phase: 40, name: 0 });
	/** until then a scroll is ours, not the person's */
	private quiet = 0;
	private el: HTMLElement | null = null;
	private char = 7.8;

	constructor(
		readonly job: Job,
		/** what stays over the window's top and bottom, in px */
		private cover: () => { top: number; bottom: number }
	) {}

	/** the rows' own element, once it is in the page */
	attach = (el: HTMLElement) => {
		this.el = el;
		this.measure();
		this.take();
		const scrolled = () => {
			this.look();
			if (performance.now() > this.quiet)
				this.pinned = !this.job.over && scrollY > 0 && left() < NEAR;
		};
		const resized = new ResizeObserver(() => this.measure());
		resized.observe(el);
		addEventListener('scroll', scrolled, { passive: true });
		document.fonts?.ready.then(() => this.measure());
		return () => {
			resized.disconnect();
			removeEventListener('scroll', scrolled);
			this.el = null;
		};
	};

	private measure() {
		const { el } = this;
		if (!el) return;
		const probe = el.querySelector<HTMLElement>('[data-probe]');
		if (probe) this.char = probe.getBoundingClientRect().width / 100 || this.char;
		const phone = matchMedia('(max-width: 820px)').matches;
		const c = phone ? COLUMNS.phone : COLUMNS.desktop;
		const beside = c.beside + (this.show.from === null ? c.from : 0);
		const cols = Math.max(20, Math.floor((el.clientWidth - beside) / this.char));
		const shape: Shape = { cols, row: c.row, phase: c.phase, name: this.show.from ? 0 : c.name };
		const line = this.reading;
		if (!this.listing.reshape(shape)) return this.look();
		this.changed();
		if (this.reached) void tick().then(() => this.to(line));
	}

	/** takes the lines the job has read since the last time */
	take() {
		const { listing, job } = this;
		if (listing.lines.length === job.lines.length) return;
		const { pinned } = this;
		listing.add(job.lines.slice(listing.lines.length));
		this.changed();
		if (pinned) void this.follow();
	}

	private changed() {
		this.version++;
		this.look();
	}

	private top = () => (this.el ? this.el.getBoundingClientRect().top : 0);

	/** reads the page's scroll: which lines to draw, and which one is being read */
	private look() {
		const { listing, el } = this;
		if (!el) return;
		const height = innerHeight;
		const top = this.top();
		const beyond = height * BEYOND;
		const [first, last] = [listing.at(-top - beyond), listing.at(height - top + beyond)];
		// drawn in steps, so a slow scroll changes the page now and then instead of all the time
		if (first < this.first || first > this.first + 20) this.first = Math.max(0, first - 10);
		if (last > this.last || last < this.last - 20) this.last = last + 10;

		// the line read moves from the eye down to the last as the page nears its end
		const eye = Math.max(EYE, 1 - (left() / height) * (1 - EYE));
		const cover = this.cover();
		const line =
			listing.shown[listing.at(cover.top + (height - cover.top - cover.bottom) * eye - top)];
		this.reached = top < height * 0.75;
		if (line === undefined) return;
		this.reading = line;
		this.at = listing.lines[line].at;
	}

	private scroll(y: number) {
		this.quiet = performance.now() + 400;
		scrollTo({ top: Math.max(0, y), behavior: 'instant' });
		this.look();
	}

	/** puts a line where it is read */
	to(line: number) {
		if (!this.el) return;
		const { listing } = this;
		const place = Math.min(listing.placeOf(line), listing.shown.length - 1);
		if (place < 0) return;
		const { top, bottom } = this.cover();
		const y = this.top() + scrollY + listing.top(place);
		this.scroll(y - top - (innerHeight - top - bottom) * EYE + this.listing.row / 2);
	}

	/** the first line printed at a moment or after it */
	when(at: Ms): number {
		const { lines } = this.listing;
		let lo = 0;
		let hi = lines.length;
		while (lo < hi) {
			const mid = (lo + hi) >> 1;
			if (lines[mid].at < at) lo = mid + 1;
			else hi = mid;
		}
		return Math.min(lo, lines.length - 1);
	}

	/** to a line, which stays picked out, with whatever hides it put away */
	pick(line: number | null, move = false) {
		this.picked = line;
		mark(line);
		if (line === null) return;
		const { shown, lines } = this.listing;
		const hidden = shown[this.listing.placeOf(line)] !== line;
		if (hidden) {
			const details = this.show.details || lines[line].detail;
			this.set({ from: null, details, folded: new Set() });
		}
		if (!move) return;
		this.pinned = false;
		if (hidden) void tick().then(() => this.to(line));
		else this.to(line);
	}

	set(show: Partial<Show>) {
		const line = this.picked ?? this.reading;
		this.show = { ...this.show, ...show };
		this.listing.set(this.show);
		if ('from' in show) this.measure();
		this.changed();
		if (this.reached && !('query' in show)) void tick().then(() => this.to(line));
	}

	/** looks for something, standing at the first match from where the page is */
	search(query: string) {
		this.set({ query });
		const { hits } = this.listing;
		const next = hits.findIndex((line) => line >= this.reading);
		this.hit = hits.length ? Math.max(0, next) : -1;
		if (this.hit >= 0) void tick().then(() => this.to(hits[this.hit]));
	}

	step(by: 1 | -1) {
		const { hits } = this.listing;
		if (!hits.length) return;
		this.hit = (this.hit + by + hits.length) % hits.length;
		this.to(hits[this.hit]);
	}

	/** the next stretch of errors after the line picked, round to the first */
	error() {
		const { errors } = this.listing;
		if (!errors.length) return;
		const from = this.picked ?? -1;
		this.pick(errors.find((line) => line > from) ?? errors[0], true);
	}

	fold(line: number) {
		const folded = new Set(this.show.folded);
		if (!folded.delete(line)) folded.add(line);
		this.show = { ...this.show, folded };
		this.listing.set(this.show);
		this.changed();
	}

	/** to the end, and there as long as lines come */
	async follow() {
		this.pinned = true;
		await tick();
		const before = this.top();
		this.scroll(document.documentElement.scrollHeight);
		const moved = before - this.top();
		if (!this.el || reduced() || moved <= 0 || moved > innerHeight) return;
		this.el.animate([{ transform: `translateY(${moved}px)` }, { transform: 'none' }], {
			duration: GLIDE,
			easing: 'cubic-bezier(0.23, 1, 0.32, 1)'
		});
	}

	/** every line that shows, as text */
	copy() {
		const { listing } = this;
		return navigator.clipboard.writeText(
			listing.shown.map((i) => listing.lines[i].text).join('\n')
		);
	}
}

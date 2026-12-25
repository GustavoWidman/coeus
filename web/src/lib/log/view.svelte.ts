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
	/** how far the page was scrolled when last heard of; a scroll to anywhere else is a person's */
	private stood = 0;
	/** a line asked for before it was read */
	private sought: number | null = null;
	/** the line the match stood at is on, or from where it was looked for */
	private match = 0;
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
		void this.find();
		const scrolled = () => {
			this.look();
			this.moved();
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

	/** a person who scrolls up lets go of the end, and one who comes back to it holds it again */
	private moved() {
		const by = scrollY - this.stood;
		this.stood = scrollY;
		if (Math.abs(by) < 1) return;
		// a page let go of past its end comes back up to it, and is at the end all along
		if (left() < 2 || (by > 0 && left() < NEAR)) this.pinned = !this.job.over;
		else if (by < 0) this.pinned = false;
	}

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
		this.keep(line);
	}

	/** has the page stand where it did in a list that was laid out again */
	private keep(line: number) {
		if (this.pinned) void this.follow();
		else if (this.reached) void tick().then(() => this.to(line));
	}

	/** takes the lines the job has read since the last time */
	take() {
		const { listing, job } = this;
		if (listing.lines.length === job.lines.length) return;
		// the page scrolls before it says so, and lines may come in between
		if (this.el) this.moved();
		const { pinned } = this;
		listing.add(job.lines.slice(listing.lines.length));
		this.changed();
		if (this.sought !== null) void this.find();
		else if (pinned) void this.follow();
	}

	/** goes to the line asked for, once the page is as long as what was read */
	private async find() {
		await tick();
		if (this.sought !== null) this.pick(this.sought, true);
	}

	private changed() {
		this.version++;
		const { hits } = this.listing;
		const next = hits.findIndex((line) => line >= this.match);
		this.hit = next < 0 ? hits.length - 1 : next;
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
		scrollTo({ top: Math.max(0, y), behavior: 'instant' });
		this.stood = scrollY;
		this.look();
	}

	/** puts a line where it is read */
	to(line: number) {
		if (!this.el) return;
		this.pinned = false;
		const { listing } = this;
		const place = Math.min(listing.placeOf(line), listing.shown.length - 1);
		if (place < 0) return;
		const { top, bottom } = this.cover();
		const y = this.top() + scrollY + listing.top(place);
		this.scroll(y - top - (innerHeight - top - bottom) * EYE + this.listing.row / 2);
	}

	/** to the first line printed at a moment or after it, or going `back` the last one before it */
	seek(at: Ms, back = false) {
		const { lines, shown } = this.listing;
		if (!shown.length) return;
		if (!this.job.over && at > lines[lines.length - 1].at) return void this.follow();
		let lo = 0;
		let hi = lines.length;
		while (lo < hi) {
			const mid = (lo + hi) >> 1;
			if (lines[mid].at < at) lo = mid + 1;
			else hi = mid;
		}
		let place = Math.min(this.listing.placeOf(lo), shown.length - 1);
		while (back && place > 0 && lines[shown[place]].at > at) place--;
		this.to(shown[place]);
	}

	/** to a line, which stays picked out, with whatever hides it put away, once it is read */
	pick(line: number | null, move = false) {
		const early = line !== null && (!this.el || line >= this.listing.lines.length);
		this.sought = early ? line : null;
		if (early) return;
		if (line !== null && !this.show.details && this.listing.brief(line)) line++;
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
		if (hidden) void tick().then(() => this.to(line));
		else this.to(line);
	}

	set(show: Partial<Show>) {
		const line = this.picked ?? this.reading;
		this.show = { ...this.show, ...show };
		this.listing.set(this.show);
		if ('from' in show) this.measure();
		this.changed();
		if (!('query' in show)) this.keep(line);
	}

	/** looks for something, standing at the first match from where the page is */
	search(query: string) {
		const line = this.reading;
		this.match = line;
		this.set({ query });
		const { hits } = this.listing;
		if (this.hit < 0) return this.keep(line);
		this.match = hits[this.hit];
		void tick().then(() => this.to(this.match));
	}

	step(by: 1 | -1) {
		const { hits } = this.listing;
		if (!hits.length) return;
		this.hit = (this.hit + by + hits.length) % hits.length;
		this.match = hits[this.hit];
		this.to(this.match);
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
		this.pinned = !this.job.over;
		await tick();
		const before = this.top();
		this.scroll(document.documentElement.scrollHeight);
		const moved = before - this.top();
		if (!this.el || reduced() || moved <= 0 || moved > innerHeight) return;
		// its parts, not the log: what they reach past its end makes the page no longer
		for (const part of this.el.children)
			part.animate([{ transform: `translateY(${moved}px)` }, { transform: 'none' }], {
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

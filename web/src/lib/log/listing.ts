/**
 * A job's log as the log view lists it: which lines show, and where each one stands. Lines only
 * ever join at the end, so a line's index is its number for good, and adding lines costs what
 * they cost, not what the log holds.
 */
import type { LogLine } from '#lib/wire/types.ts';
import { breaks, shown, type Shown } from './text.ts';

/** the measures of the list, in px besides the columns */
export interface Shape {
	/** characters a row of text holds */
	cols: number;
	/** the height of a row of text */
	row: number;
	/** the height of a phase's heading */
	phase: number;
	/**
	 * the height of the name over the first of a builder's lines, or 0 where names stand in a
	 * column of their own
	 */
	name: number;
}

export interface Show {
	/** only what this package's builder printed */
	from: string | null;
	/** lines nix repeats, and every path it copies */
	details: boolean;
	/** marks matches, and shows the details among them */
	query: string;
	/** the phases whose lines are folded away, by the index of their heading */
	folded: ReadonlySet<number>;
}

export const SHOW: Show = { from: null, details: false, query: '', folded: new Set() };

const wrong = (line: LogLine) => line.kind === 'error' || line.kind === 'failed';

export class Listing {
	readonly lines: LogLine[] = [];
	/** the lines that show, by index */
	shown: number[] = [];
	/** where each of them starts, and after the last, where the list ends */
	private tops: number[] = [0];
	/** those of them the query matches */
	hits: number[] = [];
	/** the first line of each stretch of them that says what went wrong */
	errors: number[] = [];
	private texts: Shown[] = [];
	private low: string[] = [];
	private phase = -1;

	constructor(
		private shape: Shape,
		private show: Show = SHOW
	) {}

	get cols() {
		return this.shape.cols;
	}

	get row() {
		return this.shape.row;
	}

	get height() {
		return this.tops[this.tops.length - 1];
	}

	add(lines: LogLine[]) {
		const from = this.lines.length;
		const last = from - 1;
		const listed = this.shown.at(-1) === last;
		for (const line of lines) {
			this.lines.push(line);
			const text = shown(line.text);
			this.texts.push(text);
			this.low.push(text.text.toLowerCase());
		}
		if (listed && this.brief(last) && !this.shows(last)) {
			this.shown.pop();
			this.tops.pop();
		}
		this.place(from);
	}

	set(show: Show) {
		this.show = show;
		this.again();
	}

	reshape(shape: Shape) {
		const was = this.shape;
		const same = (Object.keys(shape) as (keyof Shape)[]).every((k) => shape[k] === was[k]);
		this.shape = shape;
		if (!same) this.again();
		return !same;
	}

	text(line: number) {
		return this.texts[line];
	}

	/** whether a builder's name stands over the line at this place in the list, or beside it */
	named(place: number) {
		const line = this.shown[place];
		const from = this.lines[line].from;
		return from !== null && from !== this.lines[this.shown[place - 1]]?.from;
	}

	top(place: number) {
		return this.tops[place];
	}

	/** the place in the list that the height `y` falls in */
	at(y: number) {
		let lo = 0;
		let hi = this.shown.length;
		while (lo < hi) {
			const mid = (lo + hi) >> 1;
			if (this.tops[mid + 1] <= y) lo = mid + 1;
			else hi = mid;
		}
		return Math.min(lo, Math.max(0, this.shown.length - 1));
	}

	/** where a line stands in the list, or the first one shown after it if it does not show */
	placeOf(line: number) {
		let lo = 0;
		let hi = this.shown.length;
		while (lo < hi) {
			const mid = (lo + hi) >> 1;
			if (this.shown[mid] < line) lo = mid + 1;
			else hi = mid;
		}
		return lo;
	}

	/** a build that starts and has nothing to say before it ends, whose end says it all */
	brief(line: number) {
		const [start, end] = [this.lines[line], this.lines[line + 1]];
		return start?.kind === 'build' && end?.kind === 'build' && start.from === end.from;
	}

	private again() {
		this.shown = [];
		this.tops = [0];
		this.hits = [];
		this.errors = [];
		this.phase = -1;
		this.place(0);
	}

	private place(from: number) {
		const { lines, shape, show } = this;
		const query = show.query.toLowerCase();
		for (let i = from; i < lines.length; i++) {
			const line = lines[i];
			if (line.kind === 'phase') this.phase = i;
			const hit = query !== '' && line.kind !== 'phase' && this.low[i].includes(query);
			if (!this.shows(i, hit)) continue;
			const place = this.shown.push(i) - 1;
			if (hit) this.hits.push(i);
			if (wrong(line) && !this.follows(place)) this.errors.push(i);
			const rows = 1 + breaks(this.texts[i].text, shape.cols).length;
			const height =
				line.kind === 'phase'
					? shape.phase
					: rows * shape.row + (this.named(place) ? shape.name : 0);
			this.tops.push(this.tops[place] + height);
		}
	}

	/** whether the line at a place goes on with the error of the one before it */
	private follows(place: number) {
		const before = this.lines[this.shown[place - 1]];
		return !!before && wrong(before) && before.from === this.lines[this.shown[place]].from;
	}

	private shows(i: number, hit = this.hits.at(-1) === i) {
		const { from, details, folded } = this.show;
		const line = this.lines[i];
		const says = details || hit || (!line.detail && !this.brief(i));
		if (from !== null) return line.from === from && says;
		if (line.kind === 'phase') return true;
		if (folded.has(this.phase) && this.phase < i) return false;
		return says;
	}
}

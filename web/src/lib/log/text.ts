/**
 * How one line of a log is set in type. The log view breaks lines into rows itself instead of
 * leaving it to the browser: every glyph of the log's face is one column wide, so the height of
 * every line, and with it the place of every line in a log of any length, is known without
 * drawing one.
 */

/** columns that every row of a line after its first is set in by, so it reads as a continuation */
export const HANG = 2;

const STORE = /\/nix\/store\/[0-9a-z]{32}-/g;
const STORE_SHOWN = '/nix/store/…-';

/** a line's text as shown: store hashes cut out, and which stretches of it to dim */
export interface Shown {
	text: string;
	dim: [from: number, to: number][];
}

export function shown(line: string): Shown {
	const raw = line.replaceAll('\t', '    ').trimEnd();
	const dim: Shown['dim'] = [];
	let text = '';
	let at = 0;
	for (const m of raw.matchAll(STORE)) {
		text += raw.slice(at, m.index);
		dim.push([text.length, text.length + STORE_SHOWN.length]);
		text += STORE_SHOWN;
		at = m.index + m[0].length;
	}
	return { text: text + raw.slice(at), dim };
}

/**
 * Where each row after the first starts, in a column `cols` wide. A row ends at a space when
 * one stands in its last third, and otherwise wherever it is full.
 */
export function breaks(text: string, cols: number): number[] {
	const at: number[] = [];
	let start = 0;
	let room = Math.max(1, cols);
	while (text.length - start > room) {
		const space = text.lastIndexOf(' ', start + room);
		start = space > start + room * 0.66 ? space + 1 : start + room;
		at.push(start);
		room = Math.max(1, cols - HANG);
	}
	return at;
}

/** a stretch of a row that is set alike */
export interface Piece {
	text: string;
	dim: boolean;
	hit: boolean;
}

/** a line as rows of pieces, with the matches of a search marked in it */
export function rows(line: Shown, cols: number, query = ''): Piece[][] {
	const { text, dim } = line;
	const hits = query ? matches(text, query) : [];
	const starts = [0, ...breaks(text, cols)];
	const edges = [...dim.flat(), ...hits.flat()];
	const within = (spans: [number, number][], at: number) =>
		spans.some(([from, to]) => from <= at && at < to);
	return starts.map((start, i) => {
		const end = starts[i + 1] ?? text.length;
		const cuts = [...new Set([start, ...edges.filter((e) => e > start && e < end), end])];
		cuts.sort((a, b) => a - b);
		return cuts.slice(0, -1).map((from, k) => ({
			text: text.slice(from, cuts[k + 1]),
			dim: within(dim, from),
			hit: within(hits, from)
		}));
	});
}

function matches(text: string, query: string): [number, number][] {
	const found: [number, number][] = [];
	const low = text.toLowerCase();
	const want = query.toLowerCase();
	for (let at = low.indexOf(want); at >= 0; at = low.indexOf(want, at + want.length))
		found.push([at, at + want.length]);
	return found;
}

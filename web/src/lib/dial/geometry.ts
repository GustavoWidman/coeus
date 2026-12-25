/**
 * The dial: one ring of ticks that every reading in the app is drawn with. A tick is long once
 * what it stands for is behind, short while it is still to come. Angles are degrees clockwise
 * from twelve o'clock, lengths are units of a drawing 402 wide, centred on nought.
 */
import { PHASES, type State } from '#lib/derive/job.ts';
import type { PhaseView } from '#lib/wire/types.ts';

/** half the drawing, and the ends of a long tick */
export const HALF = 201;
export const OUTER = 166;
export const INNER = 138;

/** a colour with one meaning, on every dial */
export type Tint = 'off' | 'sleep' | 'done' | 'behind' | 'run' | 'bad' | 'warn' | 'cut';

export interface Mark {
	tint: Tint;
	d: string;
}

/** where something stands: its state, and for work under way or cut short, how far it got */
export interface Stand {
	state: State;
	phase?: PhaseView | null;
	/** the share of that phase behind it */
	within?: number;
}

export interface Ring {
	marks: Mark[];
	/** the newest long tick, apart so that it can fade in */
	fresh: (Mark & { key: number }) | null;
	/** where work is, or where it stopped */
	hand: { angle: number; tint: Tint; stopped: boolean; wrong: boolean } | null;
	/** the width of a tick */
	width: number;
}

const rad = (a: number) => ((a - 90) * Math.PI) / 180;
const at = (r: number, a: number): [number, number] => [r * Math.cos(rad(a)), r * Math.sin(rad(a))];
export const point = (r: number, a: number) => {
	const [x, y] = at(r, a);
	return { x: +x.toFixed(2), y: +y.toFixed(2) };
};
const xy = (r: number, a: number) =>
	at(r, a)
		.map((v) => v.toFixed(2))
		.join(' ');

export const ticks = (angles: number[], from: number, to: number) =>
	angles.map((a) => `M${xy(from, a)}L${xy(to, a)}`).join('');

/** an arc from `a` to `b`, or drawn the other way for a name that would stand on its head */
export function arc(r: number, a: number, b: number, back = false) {
	const large = Math.abs(b - a) > 180 ? 1 : 0;
	const [from, to] = back ? [b, a] : [a, b];
	return `M${xy(r, from)}A${r} ${r} 0 ${large} ${back ? 0 : 1} ${xy(r, to)}`;
}

/** a piece of the ring from `inner` to `outer`, what a pointer hits */
export function wedge(inner: number, outer: number, a: number, b: number) {
	const end = Math.min(b, a + 359.9);
	const large = end - a > 180 ? 1 : 0;
	return `M${xy(outer, a)}A${outer} ${outer} 0 ${large} 1 ${xy(outer, end)}L${xy(inner, end)}A${inner} ${inner} 0 ${large} 0 ${xy(inner, a)}Z`;
}

/** `n` ticks shared out by weight, at least one each */
export function share(n: number, weights: number[]): number[] {
	const sum = weights.reduce((a, b) => a + b, 0) || 1;
	const out = weights.map((w) => Math.max(1, Math.round((w / sum) * n)));
	const most = out.indexOf(Math.max(...out));
	out[most] = Math.max(1, out[most] + n - out.reduce((a, b) => a + b, 0));
	return out;
}

/** groups of ticks at one pitch over [a, b], `gap` degrees between groups */
export function spread(a: number, b: number, groups: number[], gap: number) {
	const n = groups.reduce((x, y) => x + y, 0);
	const pitch = (b - a - gap * (groups.length - 1)) / n;
	let from = a;
	const angles = groups.map((g) => {
		const list = Array.from({ length: g }, (_, i) => from + pitch * (i + 0.5));
		from += g * pitch + gap;
		return list;
	});
	return { angles, pitch };
}

const breadth = (pitch: number, r: number) => +(((pitch * Math.PI) / 180) * r * 0.5).toFixed(2);
/** how far a tick that is still to come reaches in */
const stub = (inner: number, outer: number) => outer - (outer - inner) * 0.36;

const TINT: Partial<Record<State, Tint>> = {
	running: 'run',
	failed: 'bad',
	'rolled back': 'warn',
	cancelled: 'cut',
	interrupted: 'cut'
};

/** one path for each colour, however many stretches it has */
function joined(marks: Mark[]): Mark[] {
	const all = new Map<Tint, string>();
	for (const { tint, d } of marks) if (d) all.set(tint, (all.get(tint) ?? '') + d);
	return [...all].map(([tint, d]) => ({ tint, d }));
}

/** one group of ticks for every phase, lit up to where `stand` got */
function lit(
	groups: number[][],
	stand: Stand,
	order: readonly PhaseView[],
	before: Tint,
	inner: number,
	outer: number
): Omit<Ring, 'width'> {
	const tint = TINT[stand.state] ?? 'done';
	const here = Math.max(0, stand.phase ? order.indexOf(stand.phase) : 0);
	const current = groups[here];
	const live = stand.state === 'running';
	const within = Math.min(1, Math.max(0, stand.within ?? 0));
	const n = live
		? Math.min(current.length, Math.floor(within * current.length))
		: Math.max(1, Math.round(within * current.length));
	const marks: Mark[] = [
		{
			tint: 'off',
			d: ticks([...current.slice(n), ...groups.slice(here + 1).flat()], stub(inner, outer), outer)
		},
		{ tint: before, d: ticks(groups.slice(0, here).flat(), inner, outer) },
		{ tint, d: ticks(current.slice(0, live ? Math.max(0, n - 1) : n), inner, outer) }
	];
	const last = live && n > 0 ? current[n - 1] : null;
	return {
		marks: joined(marks),
		fresh: last === null ? null : { tint, d: ticks([last], inner, outer), key: here * 1000 + n },
		hand: {
			angle: live ? current[Math.min(n, current.length - 1)] : current[n - 1],
			tint,
			stopped: !live,
			wrong: stand.state === 'failed'
		}
	};
}

/** one machine's part of the ring, its phases as wide as they usually are long */
export function sector(a: number, b: number, n: number, stand: Stand, weights: number[]): Ring {
	const { angles, pitch } = spread(a, b, share(n, weights), 0.6);
	const width = breadth(pitch, OUTER);
	const all = angles.flat();
	const whole = (tint: Tint, from: number): Ring => ({
		marks: [{ tint, d: ticks(all, from, OUTER) }],
		fresh: null,
		hand: null,
		width
	});
	switch (stand.state) {
		case 'asleep':
		case 'unreachable':
			return whole('sleep', OUTER - width);
		case 'waiting':
			return whole('off', stub(INNER, OUTER));
		case 'done':
		case 'superseded':
			return whole('done', INNER);
		case 'behind':
			return whole('behind', INNER);
	}
	const tint = TINT[stand.state] ?? 'done';
	return { ...lit(angles, stand, PHASES, tint, INNER, OUTER), width };
}

/** a stretch of a job's ring: one phase, as wide as `weight` says */
export interface Span {
	phase: PhaseView;
	weight: number;
}

const PITCH = 2;
const GAP = 3.2;
/** the least a phase is given, so that one of a second can still be seen */
const LEAST = 2;

export interface Placed extends Span {
	from: number;
	to: number;
}

/** the angles of each phase around the whole ring, in proportion to their weights */
export function place(spans: Span[]): Placed[] {
	const room = 360 - GAP * spans.length;
	const total = spans.reduce((sum, s) => sum + s.weight, 0) || 1;
	const wide = spans.map((s) => Math.max(LEAST, (s.weight / total) * room));
	const small = wide.filter((w) => w <= LEAST).reduce((x, y) => x + y, 0);
	const scale = (room - small) / (wide.reduce((x, y) => x + y, 0) - small || 1);
	let from = GAP / 2;
	return spans.map((s, i) => {
		const w = wide[i] > LEAST ? wide[i] * scale : wide[i];
		const placed = { ...s, from, to: from + w };
		from += w + GAP;
		return placed;
	});
}

/** one job on the whole ring: the phases behind it in ink, the one it is in in its colour */
export function whole(placed: Placed[], stand: Stand, inner = INNER, outer = OUTER): Ring {
	const angles = placed.map(({ from, to }) => {
		const n = Math.max(1, Math.round((to - from) / PITCH));
		return Array.from({ length: n }, (_, i) => from + ((to - from) * (i + 0.5)) / n);
	});
	const width = breadth(PITCH, outer);
	if (stand.state in TINT) {
		const order = placed.map((p) => p.phase);
		return { ...lit(angles, stand, order, 'done', inner, outer), width };
	}
	const waits = stand.state === 'waiting';
	const from = waits ? stub(inner, outer) : inner;
	return {
		marks: [{ tint: waits ? 'off' : 'done', d: ticks(angles.flat(), from, outer) }],
		fresh: null,
		hand: null,
		width
	};
}

/** a reading out of a whole on a small dial, in as many blocks as the whole has parts */
export function scale(
	share: number,
	blocks: number,
	r: number
): { all: string; lit: string; width: number } {
	const per = Math.max(1, Math.round(64 / blocks));
	const { angles, pitch } = spread(1.5, 358.5, Array(blocks).fill(per), blocks > 16 ? 2.2 : 3.4);
	const list = angles.flat();
	const n = Math.round(Math.min(1, Math.max(0, share)) * list.length);
	return {
		all: ticks(list.slice(n), r - 5, r),
		lit: ticks(list.slice(0, n), r - 11, r),
		width: breadth(pitch, r)
	};
}

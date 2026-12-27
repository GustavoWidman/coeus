/** Numbers and moments in the few forms the screens write them in. */
import type { Ms } from '#lib/wire/types.ts';

const SECOND = 1e3;
const MINUTE = 6e4;
const HOUR = 36e5;
const DAY = 864e5;
const MiB = 2 ** 20;
const GB = 1e9;

export const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;

const pad = (x: number) => String(x).padStart(2, '0');

/** how long something took or has run, as a stopwatch reads: `8:21`, `1:04:09` */
export function clock(ms: number): string {
	const s = Math.max(0, Math.floor(ms / SECOND));
	const h = Math.floor(s / 3600);
	const m = Math.floor(s / 60) % 60;
	return h ? `${h}:${pad(m)}:${pad(s % 60)}` : `${m}:${pad(s % 60)}`;
}

/** a length of time where only its size matters: `40 seconds`, `3 min`, `11 h`, `60 days` */
export function span(ms: number): string {
	if (ms < MINUTE) return plural(Math.max(1, Math.round(ms / SECOND)), 'second');
	if (ms < HOUR) return `${Math.round(ms / MINUTE)} min`;
	if (ms < 2 * DAY) return `${Math.round(ms / HOUR)} h`;
	return `${Math.round(ms / DAY)} days`;
}

/** when something happened, seen from now: `just now`, `4 min ago`, and past a week its day */
export function ago(t: Ms, now: Ms): string {
	const d = now - t;
	if (d < 45 * SECOND) return 'just now';
	if (d > 7 * DAY) return date(t);
	return `${span(d)} ago`;
}

/** `16:07` */
export function time(t: Ms): string {
	const d = new Date(t);
	return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

const date = (t: Ms) =>
	new Date(t).toLocaleDateString('en-GB', { day: 'numeric', month: 'long' }).toLowerCase();

const midnight = (t: Ms) => new Date(t).setHours(0, 0, 0, 0);

/** the day something falls on: `today`, `yesterday`, `wednesday 23 december` */
export function day(t: Ms, now: Ms): string {
	const days = Math.round((midnight(now) - midnight(t)) / DAY);
	if (days === 0) return 'today';
	if (days === 1) return 'yesterday';
	if (days === -1) return 'tomorrow';
	return new Date(t)
		.toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long' })
		.replace(',', '')
		.toLowerCase();
}

/** when something is, as short as still says it: `16:07`, `yesterday at 16:07` */
export const moment = (t: Ms, now: Ms) =>
	midnight(t) === midnight(now) ? time(t) : `${day(t, now)} at ${time(t)}`;

/** a change in size, with its sign: `+6.1 MiB`, `−1.2 GiB` */
export function delta(bytes: number): string {
	const mib = Math.abs(bytes) / MiB;
	const text = mib >= 1000 ? `${(mib / 1024).toFixed(1)} GiB` : `${mib.toFixed(1)} MiB`;
	if (text === '0.0 MiB') return text;
	return (bytes > 0 ? '+' : '−') + text;
}

/** a sentence of nix's without the hashes and folders of the store paths in it */
export const plain = (text: string) =>
	text.replace(/'?\/nix\/store\/[0-9a-z]{32}-([^\s':,]+)'?/g, (_, path: string) =>
		path.slice(path.lastIndexOf('/') + 1).replace(/\.drv$/, '')
	);

/** an amount of data moved: `402 MiB`, `1.2 GiB` */
export function amount(bytes: number): string {
	const mib = bytes / MiB;
	if (mib < 1) return `${Math.ceil(bytes / 1024)} KiB`;
	return mib >= 1000 ? `${(mib / 1024).toFixed(1)} GiB` : `${Math.round(mib)} MiB`;
}

/** a reading out of a whole, in the whole's unit: `['88', 'of 128 GB']`, `['2.9', 'of 3.7 TB']` */
export function share(used: number, total: number): [string, string] {
	const [unit, name] = total >= 1000 * GB ? [1000 * GB, 'TB'] : [GB, 'GB'];
	const show = (bytes: number) => {
		const n = bytes / unit;
		return n < 10 && name === 'TB' ? n.toFixed(1) : String(Math.round(n));
	};
	const first = used / unit < 10 ? (used / unit).toFixed(1) : show(used);
	return [first, `of ${show(total)} ${name}`];
}

export const short = (rev: string) => rev.slice(0, 7);

/** `lab`, `lab and altar`, `lab, altar and mini` */
export function names(list: readonly string[]): string {
	if (list.length < 2) return list.join('');
	return `${list.slice(0, -1).join(', ')} and ${list[list.length - 1]}`;
}

/** Jobs laid out against time: one axis, and what each job did along it. */
import { course, spent, stateOf, type Reading, type State, type Usual } from '#lib/derive/job.ts';
import type { JobCard, Ms, PhaseView } from '#lib/wire/types.ts';

export interface Axis {
	from: Ms;
	to: Ms;
}

/** how far along the axis a moment is, 0 to 100, for a style in percent */
export const along = ({ from, to }: Axis, t: Ms) =>
	(100 * (Math.min(Math.max(t, from), to) - from)) / Math.max(1, to - from);

const STEPS = [5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 14400].map((s) => s * 1000);

/** the longest even step that marks an axis at most `most` times */
export const step = (length: Ms, most: number) =>
	STEPS.find((s) => length / s <= most) ?? Math.ceil(length / most / 3_600_000) * 3_600_000;

/** the moments an axis is marked at, as time since its start */
export function marks({ from, to }: Axis, most: number): Ms[] {
	const by = step(to - from, most);
	const out: Ms[] = [];
	// the last one keeps clear of the end, where the axis has something else to say
	for (let t = 0; t < to - from - by * 0.25; t += by) out.push(t);
	return out;
}

/** where an axis ends that has to hold `length`, at a round time so it seldom moves */
export const round = (length: Ms) => Math.ceil(length / step(length, 7)) * step(length, 7);

/** how long an axis is while what it shows goes on: it grows by whole steps and never shrinks */
export function reach() {
	let longest = 0;
	return (length: Ms, live: boolean) =>
		(longest = live ? Math.max(longest, round(length * 1.02)) : length * 1.02);
}

/** `past` is over, `change` is what changed the machine, `ahead` is still to come */
export type Tone = 'past' | 'change' | 'run' | 'bad' | 'warn' | 'cut' | 'ahead';

export interface Segment {
	/** unset while the job's log, which has its phases, was not read */
	phase: PhaseView | null;
	from: Ms;
	to: Ms;
	tone: Tone;
}

const STOPPED: Partial<Record<State, Tone>> = {
	failed: 'bad',
	'rolled back': 'warn',
	cancelled: 'cut',
	interrupted: 'cut'
};

export function segments(
	job: JobCard,
	reading: Reading | null,
	usually: Usual,
	now: Ms
): Segment[] {
	if (job.started_at === null) return [];
	const is = stateOf(job);
	const last = STOPPED[is];
	// one that runs with nothing to say where it is runs on a machine nobody reaches
	const going = reading ? 'run' : 'cut';
	const took = spent(job, now);
	if (!took.length)
		return [
			{
				phase: null,
				from: job.started_at,
				to: job.finished_at ?? now,
				tone: last ?? (is === 'running' ? going : 'past')
			}
		];

	let at = job.phases[0].started_at;
	const out: Segment[] = took.map(({ phase, ms }, i) => {
		const from = at;
		at += ms;
		const end = i === took.length - 1;
		const tone = end && is === 'running' ? going : end && last ? last : null;
		return { phase, from, to: at, tone: tone ?? (phase === 'activating' ? 'change' : 'past') };
	});
	if (!reading) return out;

	const ahead = course(job);
	const later = ahead.slice(ahead.indexOf(reading.phase) + 1);
	const rest = reading.left - later.reduce((sum, p) => sum + usually[p], 0);
	if (rest > 0) out.push({ phase: reading.phase, from: at, to: (at += rest), tone: 'ahead' });
	for (const phase of later)
		out.push({ phase, from: at, to: (at += usually[phase]), tone: 'ahead' });
	return out;
}

/** How a deployment stands, put together from its machines. */
import type {
	DeploymentRow,
	DeploymentView,
	JobCard,
	LiveProgress,
	MachineCard,
	Ms,
	Verdict
} from '#lib/wire/types.ts';
import { ago, clock, names, plural } from './format.ts';
import { read, stateOf, usual, type Reading, type State } from './job.ts';
import { past } from './machine.ts';
import { changes } from './source.ts';

const VERDICTS: Record<Verdict, State> = {
	waiting: 'waiting',
	running: 'running',
	done: 'done',
	superseded: 'superseded',
	failed: 'failed',
	rolled_back: 'rolled back',
	cancelled: 'cancelled',
	interrupted: 'interrupted',
	pending: 'waiting',
	catching_up: 'running',
	caught_up: 'done'
};

export const verdict = (row: DeploymentRow): State => VERDICTS[row.verdict];

/** machines that follow the ref instead of being ordered say when they come */
export const follows = (row: DeploymentRow) => row.wave === null;

export interface Standing {
	state: State;
	/** an ordered machine still has work to do */
	live: boolean;
	/** the wave under way, or the last one, counting from 1 */
	wave: number;
	/** ordered machines, by how they ended */
	ordered: DeploymentRow[];
	failed: DeploymentRow[];
	/** the machine whose job runs, the one that needs longest first */
	running: { row: DeploymentRow; reading: Reading }[];
	elapsed: Ms;
	started: Ms;
	ended: Ms | null;
	/** the reading of the machine that needs longest, which the whole waits for */
	slowest: Reading | null;
}

export type Find = (host: string) => { card?: MachineCard; progress?: LiveProgress };

export function standing(d: DeploymentView, find: Find, now: Ms): Standing {
	const ordered = d.rows.filter((r) => !follows(r));
	const states = ordered.map(verdict);
	const live = states.some((s) => s === 'running' || s === 'waiting');
	const failed = ordered.filter((r) => ['failed', 'rolled back'].includes(verdict(r)));

	const running = ordered.flatMap((row) => {
		const { card, progress } = find(row.host);
		const job = row.job;
		if (!job || stateOf(job) !== 'running') return [];
		const reading = read(job, progress, usual(card?.state ? past(card.state) : []), now);
		return reading ? [{ row, reading }] : [];
	});
	running.sort((a, b) => b.reading.left - a.reading.left);

	const open = d.waves.findIndex((w) => w.settled_at === null);
	// an order replaced while it waited is over the moment it starts, hours later perhaps
	const ran = ordered.flatMap(({ job }) => (worked(job) ? [job] : []));
	const from = ran.length ? Math.min(...ran.map((j) => j.started_at)) : d.ordered_at;
	const last = ran.length ? Math.max(...ran.map((j) => j.finished_at ?? 0)) : d.settled_at;
	const ended = live ? null : last;

	return {
		state: !live
			? settled(states, failed.length)
			: states.every((s) => s === 'waiting')
				? 'waiting'
				: 'running',
		live,
		wave: open < 0 ? d.waves.length : open + 1,
		ordered,
		failed,
		running,
		elapsed: Math.max(0, (ended ?? now) - from),
		started: from,
		ended,
		slowest: running[0]?.reading ?? null
	};
}

/** whether a job had any time to do something in */
export const worked = (job: JobCard | null): job is JobCard & { started_at: Ms } =>
	job?.started_at != null && (job.finished_at === null || job.finished_at > job.started_at);

function settled(states: State[], failed: number): State {
	if (failed) return states.every((s) => s !== 'failed') ? 'rolled back' : 'failed';
	for (const s of ['cancelled', 'interrupted'] as const) if (states.includes(s)) return s;
	if (states.length && states.every((s) => s === 'superseded')) return 'superseded';
	return 'done';
}

/**
 * the order the fleet screen is about: the newest that has a machine at work, before one that
 * waits behind it, before the newest that changed machines
 */
export function foremost(
	all: readonly DeploymentView[],
	stands: (d: DeploymentView) => Standing
): DeploymentView | undefined {
	const live = all.filter((d) => stands(d).live);
	return (
		live.find((d) => stands(d).state === 'running') ??
		live[0] ??
		all.find((d) => changes(d.action)) ??
		all[0]
	);
}

/** the result of a deployment in a few words: `wave 3 of 3`, `1 of 6 failed` */
export function result(d: DeploymentView, s: Standing): string {
	if (s.state === 'waiting') return 'waiting';
	if (s.live)
		return d.waves.length > 1 ? `running, wave ${s.wave} of ${d.waves.length}` : 'running';
	if (s.failed.length && s.ordered.length > 1)
		return `${s.failed.length} of ${s.ordered.length} ${s.state}`;
	return s.state;
}

/** where a deployment is or how it went, around the one clock a line of it shows */
export function story(
	d: DeploymentView,
	s: Standing,
	now: Ms
): { before: string; clock: string; after: string } {
	const took = clock(s.elapsed);
	if (s.state === 'waiting') {
		const on = names(s.ordered.map((r) => r.host));
		return { before: `waiting on ${on} for `, clock: took, after: '' };
	}
	if (s.live) {
		const on = names(s.running.map((r) => r.row.host).sort());
		const wave = d.waves.length > 1 ? `, wave ${s.wave} of ${d.waves.length}` : '';
		return { before: 'running for ', clock: took, after: `${on && `, now on ${on}`}${wave}` };
	}
	const when = s.ended === null ? '' : ` ${ago(s.ended, now)}`;
	const all = plural(s.ordered.length, 'machine');
	const on =
		s.failed.length && s.ordered.length > 1
			? `${s.failed.length} of ${all}`
			: s.ordered.length > 1
				? all
				: names(s.ordered.map((r) => r.host));
	return s.elapsed
		? { before: `${s.state} on ${on}${when}, after `, clock: took, after: '' }
		: { before: `${s.state} on ${on}${when}`, clock: '', after: '' };
}

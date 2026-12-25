/** How a deployment stands, put together from its machines. */
import type {
	DeploymentRow,
	DeploymentView,
	LiveProgress,
	MachineCard,
	Ms,
	Verdict
} from '#lib/wire/types.ts';
import { read, state as jobState, usual, type Reading, type State } from './job.ts';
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
	ended: Ms | null;
	left: Ms | null;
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
		if (!job || jobState(job) !== 'running') return [];
		const reading = read(job, progress, usual(card?.state ? past(card.state) : []), now);
		return reading ? [{ row, reading }] : [];
	});
	running.sort((a, b) => b.reading.left - a.reading.left);

	const open = d.waves.findIndex((w) => w.settled_at === null);
	const started = Math.min(...ordered.map((r) => r.job?.started_at ?? Infinity), Infinity);
	const from = Number.isFinite(started) ? started : d.ordered_at;
	const ended = live ? null : d.settled_at;

	return {
		state: live ? 'running' : settled(states, failed.length),
		live,
		wave: open < 0 ? d.waves.length : open + 1,
		ordered,
		failed,
		running,
		elapsed: Math.max(0, (ended ?? now) - from),
		ended,
		left: running.length ? running[0].reading.left : null
	};
}

function settled(states: State[], failed: number): State {
	if (failed) return states.every((s) => s !== 'failed') ? 'rolled back' : 'failed';
	for (const s of ['cancelled', 'interrupted'] as const) if (states.includes(s)) return s;
	if (states.length && states.every((s) => s === 'superseded')) return 'superseded';
	return 'done';
}

/** the newest order that changes machines, which the fleet screen is about */
export const newest = (all: readonly DeploymentView[]) => all.find((d) => changes(d.action));

/** the result of a deployment in a few words: `wave 3 of 3`, `1 of 6 failed` */
export function result(d: DeploymentView, s: Standing): string {
	if (s.live) return d.waves.length > 1 ? `running, wave ${s.wave} of ${d.waves.length}` : 'running';
	if (s.failed.length && s.ordered.length > 1)
		return `${s.failed.length} of ${s.ordered.length} ${s.state}`;
	return s.state;
}

/** How a job stands: the one place its many states become the few a person tells apart. */
import type {
	JobCard,
	LiveProgress,
	Ms,
	OutcomeView,
	PhaseView,
	TallyView
} from '#lib/wire/types.ts';
import { clock, plain } from './format.ts';

export const PHASES: readonly PhaseView[] = [
	'preparing',
	'fetching',
	'evaluating',
	'building',
	'activating',
	'verifying'
];

/** every state a job, a machine or a deployment is shown in, each with its own mark */
export type State =
	| 'done'
	| 'running'
	| 'waiting'
	| 'failed'
	| 'rolled back'
	| 'cancelled'
	| 'interrupted'
	| 'superseded'
	| 'behind'
	| 'frozen'
	| 'asleep'
	| 'unreachable';

/** how long each phase takes, in ms; what a machine's own past does not say is typical */
export type Usual = Record<PhaseView, Ms>;

export const TYPICAL: Usual = {
	preparing: 1_000,
	fetching: 4_000,
	evaluating: 35_000,
	building: 110_000,
	activating: 19_000,
	verifying: 8_000
};

const ENDED: Record<OutcomeView['kind'], State> = {
	succeeded: 'done',
	up_to_date: 'done',
	cancelled: 'cancelled',
	interrupted: 'interrupted',
	superseded: 'superseded',
	failed: 'failed',
	rolled_back: 'rolled back'
};

export function stateOf(job: JobCard): State {
	switch (job.state.kind) {
		case 'queued':
			return 'waiting';
		case 'running':
			return 'running';
		case 'finished':
			return ENDED[job.state.outcome.kind];
	}
}

/** the phases a job goes through when nothing stops it */
export function course(job: JobCard): PhaseView[] {
	const made = job.source.kind !== 'generation';
	const passes: Record<PhaseView, boolean> = {
		preparing: true,
		fetching: made,
		evaluating: made,
		building: made,
		activating: job.action !== 'build',
		verifying: job.action === 'switch' || job.action === 'test'
	};
	return PHASES.filter((p) => passes[p]);
}

/** the phase a job is in, or stopped in */
export function phase(job: JobCard): PhaseView | null {
	if (job.state.kind === 'running') return job.state.phase;
	if (job.state.kind === 'finished') {
		const { outcome } = job.state;
		if (outcome.kind === 'failed' || outcome.kind === 'rolled_back') return outcome.phase;
	}
	return job.phases.at(-1)?.phase ?? null;
}

/** why a job failed or was rolled back, in one line */
export function cause(job: JobCard): string | null {
	const outcome = job.state.kind === 'finished' ? job.state.outcome : null;
	return outcome && 'message' in outcome ? plain(outcome.message) : null;
}

export const elapsed = (job: JobCard, now: Ms): Ms =>
	job.started_at === null ? 0 : Math.max(0, (job.finished_at ?? now) - job.started_at);

/** how long a job spent in each phase it entered, the one it is in still counting */
export const spent = (job: JobCard, now: Ms): { phase: PhaseView; ms: Ms }[] =>
	job.phases.map((p) => ({
		phase: p.phase,
		ms: Math.max(0, (p.ended_at ?? job.finished_at ?? now) - p.started_at)
	}));

const median = (list: number[]) => {
	const sorted = [...list].sort((a, b) => a - b);
	return sorted[Math.floor(sorted.length / 2)];
};

/** how long each phase took in the machine's last few jobs that went well */
export function usual(jobs: readonly JobCard[]): Usual {
	const good = jobs.filter((j) => stateOf(j) === 'done' && j.phases.length > 1).slice(0, 5);
	const out = { ...TYPICAL };
	for (const p of PHASES) {
		const took = good.flatMap((j) => spent(j, 0).filter((s) => s.phase === p));
		if (took.length) out[p] = Math.max(1_000, median(took.map((s) => s.ms)));
	}
	return out;
}

export const progressOf = (job: JobCard, p: LiveProgress | undefined) =>
	p?.job === job.id ? p : undefined;

const ratio = (t: TallyView) => (t.expected ? Math.min(1, t.done / t.expected) : null);

/** the share of a build that is behind it, by what nix has built and downloaded, if it said */
function built(p: LiveProgress): number | null {
	const builds = ratio(p.builds);
	const downloads = ratio(p.downloads);
	if (builds === null || downloads === null) return builds ?? downloads;
	return 0.8 * builds + 0.2 * downloads;
}

/** where a running job is, and how long it still needs */
export interface Reading {
	phase: PhaseView;
	/** the share of that phase behind it, 0 to 1 */
	within: number;
	/** builds done of those nix expects, while it builds */
	builds: { done: number; of: number } | null;
	left: Ms;
	/** it takes longer than it usually does, so `left` says little */
	late: boolean;
}

export function read(
	job: JobCard,
	p: LiveProgress | undefined,
	usually: Usual,
	now: Ms
): Reading | null {
	if (job.state.kind !== 'running') return null;
	const { phase } = job.state;
	const live = progressOf(job, p);
	const inside = Math.max(0, now - (job.phase_started_at ?? job.started_at ?? now));
	const expected = usually[phase];

	let within = Math.min(0.95, inside / expected);
	// a phase that outlasts what is usual is taken to end soon, never to have ended
	let left = Math.max(expected - inside, expected * 0.1);
	const share = phase === 'building' && live ? built(live) : null;
	if (share !== null) {
		within = share;
		if (share > 0.08 && inside > 10_000) left = (inside * (1 - share)) / share;
	}
	const ahead = course(job);
	for (const later of ahead.slice(ahead.indexOf(phase) + 1)) left += usually[later];

	const builds =
		phase === 'building' && live && live.builds.expected
			? { done: live.builds.done, of: live.builds.expected }
			: null;
	const late = share === null && inside > expected * 1.5 && inside - expected > 20_000;
	return { phase, within, builds, left, late };
}

/** what a running job does right now: `building 14 of 31` */
export const doing = (r: Reading) =>
	r.builds ? `building ${r.builds.done} of ${r.builds.of}` : r.phase;

/** the share of a whole job behind it, for the marks that show one number */
export function overall(job: JobCard, r: Reading, usually: Usual): number {
	const phases = course(job);
	const total = phases.reduce((sum, p) => sum + usually[p], 0);
	const before = phases.slice(0, phases.indexOf(r.phase)).reduce((sum, p) => sum + usually[p], 0);
	return (before + r.within * usually[r.phase]) / total;
}

/** time left, as coarse as an estimate deserves */
export function eta({ left, late }: { left: Ms; late: boolean }): string {
	if (late) return 'longer than usual';
	if (left > 90_000) return `about ${Math.round(left / 60_000)} min left`;
	if (left > 40_000) return 'about 1 min left';
	return 'under a minute left';
}

/** how far into a phase a job that stopped there got, by how long that phase usually takes */
export function reached(job: JobCard, usually: Usual): number {
	const last = spent(job, job.finished_at ?? 0).at(-1);
	return last ? Math.min(0.92, last.ms / usually[last.phase]) : 0;
}

/** how a job went, in a line: `done in 5:11`, `failed while building` */
export function went(job: JobCard, now: Ms): string {
	const s = stateOf(job);
	const { state: at } = job;
	switch (s) {
		case 'done':
			return at.kind === 'finished' && at.outcome.kind === 'up_to_date'
				? 'nothing to change'
				: `done in ${clock(elapsed(job, now))}`;
		case 'failed':
			return `failed while ${phase(job)}`;
		case 'rolled back':
			return `rolled back after ${phase(job)}`;
		case 'superseded':
			return 'replaced by a newer job';
		default:
			return s;
	}
}

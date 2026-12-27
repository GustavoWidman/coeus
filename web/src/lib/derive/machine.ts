/**
 * How a machine stands. What it runs and how its last job went are two facts: a preview that
 * failed leaves it as fine as it was, and a deploy that failed leaves it on what it ran before.
 */
import type {
	FreezeView,
	JobCard,
	LiveProgress,
	MachineCard,
	MachineState,
	Ms,
	VitalsView
} from '#lib/wire/types.ts';
import { span } from './format.ts';
import { doing, overall, phase, read, stateOf, usual, type Reading, type State } from './job.ts';
import { changes } from './source.ts';

/** a machine, and since when it reboots if this device told it to */
export type Card = MachineCard & { rebooting?: Ms };

/** a machine still in reach this long after it was told to reboot is back, or never went */
const GOING = 60_000;
/** one out of reach for longer than this has more wrong with it than a reboot */
const COMING = 10 * 60_000;

export interface Status {
	state: State;
	/** one word where there is room for one, and none while there is nothing to say */
	word: string;
	/** what stands under its name */
	line: string;
	/** the share of a running job behind it */
	share: number;
	/** where its running job is */
	reading: Reading | null;
	/** the job that put it in this state */
	job: JobCard | null;
}

/** every finished job a card holds, newest first */
export function past(s: MachineState): JobCard[] {
	const { recent, last_deploy: last } = s;
	return last && !recent.some((j) => j.id === last.id) ? [...recent, last] : recent;
}

/** how many commits a machine is behind the ref it follows, if that is known */
export function behind(s: MachineState | null): number | null {
	if (!s?.follow) return null;
	const { deployed, follow } = s;
	if (follow.behind !== null) return follow.behind;
	if (deployed?.kind === 'git' && deployed.rev === follow.latest?.rev) return 0;
	return null;
}

/**
 * the freeze a machine is under. one out of reach cannot say that its freeze ended, which it
 * does on time all the same
 */
export const freeze = (s: MachineState | null | undefined, now: Ms): FreezeView | null =>
	s?.frozen && now < s.frozen.until ? s.frozen : null;

/** whether a machine takes orders now */
export const ready = (card: MachineCard, now: Ms) =>
	card.link.kind === 'connected' && !freeze(card.state, now);

/** since when nobody has heard how a job goes, if its machine went out of reach in the middle */
export const unheard = (card: MachineCard | undefined, job: JobCard | null): Ms | null =>
	job && job.state.kind !== 'finished' && card?.link.kind === 'unreachable'
		? card.link.since
		: null;

/** a new kernel or a deploy meant for the next boot waits for one */
export const reboots = (s: MachineState | null) => !!s && (s.reboot_required || s.pending_boot);

const still = (state: State, word: string, line: string, job: JobCard | null = null): Status => ({
	state,
	word,
	line,
	share: 0,
	reading: null,
	job
});

export function status(card: Card, p: LiveProgress | undefined, now: Ms): Status {
	const { link, state: s, rebooting } = card;
	const late = behind(s);
	const lag = late ? `${late} behind` : '';
	const last = s?.last_deploy ?? null;

	if (rebooting && now - rebooting < (link.kind === 'connected' ? GOING : COMING))
		return still('waiting', 'rebooting', 'rebooting', last);
	if (link.kind === 'unreachable') {
		const { reason } = link;
		if (reason.kind === 'offline') {
			const seen = reason.last_seen ?? s?.seen_at;
			const since = seen ? `asleep for ${span(now - seen)}` : 'asleep';
			return still('asleep', 'asleep', lag ? `asleep, ${lag}` : since, last);
		}
		const word = reason.kind === 'refused' ? 'refused' : 'unreachable';
		return still('unreachable', word, `${word} for ${span(now - link.since)}`, last);
	}
	if (!s) return still('waiting', '', 'connecting');

	if (s.running) {
		const usually = usual(past(s));
		const reading = read(s.running, p, usually, now);
		if (reading)
			return {
				state: 'running',
				word: reading.phase,
				line: doing(reading),
				share: overall(s.running, reading, usually),
				reading,
				job: s.running
			};
	}
	if (s.next) return still('waiting', 'waiting', 'starting its job', s.next);

	const frozen = freeze(s, now);
	if (frozen)
		return still('frozen', 'frozen', `frozen for another ${span(frozen.until - now)}`, last);
	const went = last && stateOf(last);
	if (last && (went === 'failed' || went === 'rolled back') && late !== 0)
		return still(
			went,
			went,
			went === 'failed' ? `failed while ${phase(last)}` : `rolled back after ${phase(last)}`,
			last
		);
	if (s.daemon === 'restarting') return still('done', 'updating', 'updating coeus', last);
	if (s.follow?.paused)
		return still('done', 'paused', `stopped following ${s.follow.git_ref}`, last);
	if (late) return still('behind', lag, lag, last);
	if (reboots(s)) return still('done', 'reboot', 'waits for a reboot', last);
	return still('done', '', 'current', last);
}

/** the shares of a machine that are in use; one asleep is only known to keep what is on its disk */
export function load(card: MachineCard | undefined, v: VitalsView | undefined) {
	const awake = card?.link.kind === 'connected';
	return {
		cpu: awake ? v?.cpu : undefined,
		memory: awake && v ? v.memory_used / v.memory_total : undefined,
		disk: v && v.disk_used / v.disk_total
	};
}

/** the newest deploy that failed on a machine and still matters */
export function broken(card: MachineCard, now: Ms): JobCard | null {
	const { state, job } = status(card, undefined, now);
	return (state === 'failed' || state === 'rolled back') && job && changes(job.action) ? job : null;
}

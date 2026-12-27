import { describe, expect, test } from 'vitest';
import {
	card,
	commit,
	deployment,
	finished,
	host,
	job,
	phases,
	progress,
	row,
	state as machine,
	T
} from '#lib/test/cards.ts';
import type {
	BuildSpan,
	DeploymentView,
	JobStateView,
	MachineCard,
	OutcomeView
} from '#lib/wire/types.ts';
import { telling } from './builds.ts';
import { foremost, result, standing, story, type Find } from './deployment.ts';
import { course, doing, eta, overall, read, stateOf, TYPICAL, usual, went } from './job.ts';
import { behind, broken, ready, status, unheard } from './machine.ts';
import { kind, runs, title } from './source.ts';

const failed: OutcomeView = {
	kind: 'failed',
	phase: 'building',
	message: 'zfs-kernel failed to build'
};
const s = 1_000;

describe('job', () => {
	test('usual times are the median of the last good jobs, and typical where they say nothing', () => {
		const good = (id: number, ...took: number[]) =>
			finished(id, { kind: 'succeeded' }, T, { phases: phases(T - 9e6, ...took) });
		const bad = finished(9, failed, T, { phases: phases(T - 9e6, 1, 1, 1, 900) });
		const got = usual([bad, good(3, 2, 4, 30, 60), good(2, 2, 4, 50, 80), good(1, 2, 4, 40, 300)]);
		expect(got.building).toBe(80 * s);
		expect(got.evaluating).toBe(40 * s);
		expect(got.activating).toBe(TYPICAL.activating);
	});

	const building = job({ phase_started_at: T - 60 * s });

	test('a build is as far as nix says it is, and needs as long as it has been going', () => {
		const p = progress({
			builds: { done: 15, expected: 30, running: 2, failed: 0 },
			downloads: { done: 10, expected: 20, running: 0, failed: 0 }
		});
		const r = read(building, p, TYPICAL, T)!;
		expect(r.within).toBeCloseTo(0.5);
		expect(r.left).toBeCloseTo(60 * s + TYPICAL.activating + TYPICAL.verifying);
		expect(doing(r)).toBe('building 15 of 30');
		expect(overall(building, r, TYPICAL)).toBeGreaterThan(0.4);
	});

	test('without numbers a phase goes by the clock, and never claims to be over', () => {
		const r = read(building, undefined, { ...TYPICAL, building: 30 * s }, T)!;
		expect(r.within).toBe(0.95);
		expect(r.left).toBe(3 * s + TYPICAL.activating + TYPICAL.verifying);
		expect(doing(r)).toBe('building');
	});

	test('progress of another job says nothing about this one', () => {
		expect(read(building, progress({ job: 60 }), TYPICAL, T)!.builds).toBeNull();
	});

	test.each([
		[{ kind: 'succeeded' }, 'done', 'done in 1:00'],
		[{ kind: 'up_to_date' }, 'done', 'nothing to change'],
		[failed, 'failed', 'failed while building'],
		[
			{ ...failed, kind: 'rolled_back', phase: 'verifying' },
			'rolled back',
			'rolled back after verifying'
		],
		[{ kind: 'superseded', by: 62 }, 'superseded', 'replaced by a newer job'],
		[{ kind: 'cancelled' }, 'cancelled', 'cancelled']
	] as [OutcomeView, string, string][])('%o', (outcome, is, line) => {
		const j = finished(1, outcome, T);
		expect(stateOf(j)).toBe(is);
		expect(went(j, T)).toBe(line);
	});

	test('time left is as coarse as an estimate deserves', () => {
		const of = (left: number, late = false) => eta({ left, late });
		expect(of(200 * s)).toBe('about 3 min left');
		expect(of(62 * s)).toBe('about 1 min left');
		expect(of(9 * s)).toBe('under a minute left');
		expect(of(9 * s, true)).toBe('longer than usual');
	});

	test('goes through the phases its source and action need', () => {
		const phases = ['preparing', 'fetching', 'evaluating', 'building', 'activating', 'verifying'];
		expect(course(job())).toEqual(phases);
		expect(course(job({ action: 'build' }))).toEqual(phases.slice(0, 4));
		expect(course(job({ action: 'boot' }))).toEqual(phases.slice(0, 5));
		expect(course(job({ source: { kind: 'generation', number: 3 } }))).toEqual([
			'preparing',
			'activating',
			'verifying'
		]);
	});
});

describe('machine', () => {
	const follow = { git_ref: 'main', latest: null, paused: false };
	const deploy = finished(60, failed, T - 60 * s);

	test('a failed preview leaves a machine as fine as it was', () => {
		const preview = finished(62, failed, T, { action: 'build' });
		const c = card('lab', { recent: [preview], follow: { ...follow, behind: 0 } });
		expect(status(c, undefined, T)).toMatchObject({ state: 'done', word: '', line: 'current' });
		expect(broken(c, T)).toBeNull();
	});

	test('a failed deploy marks it until it runs what the deploy was to bring', () => {
		const at = (behind: number | null) =>
			card('lab', { last_deploy: deploy, follow: { ...follow, behind } });
		expect(status(at(1), undefined, T)).toMatchObject({
			state: 'failed',
			line: 'failed while building'
		});
		expect(broken(at(1), T)).toBe(deploy);
		expect(status(at(0), undefined, T).state).toBe('done');
	});

	test('a running job comes before how the last one went', () => {
		const c = card('lab', { running: job(), last_deploy: deploy });
		const got = status(c, progress(), T);
		expect(got).toMatchObject({ state: 'running', word: 'building', line: 'building 194 of 388' });
	});

	test('a machine that is asleep says how far behind it is, or for how long', () => {
		const link: MachineCard['link'] = {
			kind: 'unreachable',
			since: T - 3_600_000,
			reason: { kind: 'offline', last_seen: T - 11 * 3_600_000 }
		};
		const late = card('laptop', { follow: { ...follow, behind: 3 } }, link);
		expect(status(late, undefined, T)).toMatchObject({ state: 'asleep', line: 'asleep, 3 behind' });
		expect(status(card('laptop', {}, link), undefined, T).line).toBe('asleep for 11 h');
	});

	test('a frozen machine says so until its freeze is over, heard from or not', () => {
		const frozen = {
			by: { kind: 'user', user: 'gustavo', host: 'altar' } as const,
			reason: 'benchmarks',
			since: T - 3_600_000,
			until: T + 11 * 3_600_000
		};
		const c = card('lab', { frozen, last_deploy: deploy, follow: { ...follow, behind: 3 } });
		expect(status(c, undefined, T)).toMatchObject({
			state: 'frozen',
			line: 'frozen for another 11 h'
		});
		expect(ready(c, T)).toBe(false);
		expect(status(c, undefined, frozen.until).state).toBe('failed');
		expect(ready(c, frozen.until)).toBe(true);
		// what it took on before still runs
		const at = card('lab', { frozen, running: job() });
		expect(status(at, progress(), T).state).toBe('running');
	});

	test('a machine told to reboot is rebooting until it had the time to come back', () => {
		const told = { ...card('lab', { reboot_required: true }), rebooting: T };
		const gone: MachineCard['link'] = {
			kind: 'unreachable',
			since: T + 5 * s,
			reason: { kind: 'offline', last_seen: T }
		};
		const word = (c: Parameters<typeof status>[0], after: number) =>
			status(c, undefined, T + after * s).word;
		expect(word(told, 0)).toBe('rebooting');
		expect(word(told, 60)).toBe('reboot');
		expect(word({ ...told, link: gone }, 60)).toBe('rebooting');
		expect(word({ ...told, link: gone }, 600)).toBe('asleep');
	});

	test('on the followed commit it is current even if nobody counted', () => {
		const rev = '91f0e2a6238c2f455a5265a1111c070585c7553c';
		const latest = { rev, committed_at: T };
		expect(behind(machine({ follow: { ...follow, latest, behind: null } }))).toBe(0);
		expect(behind(machine({ follow: { ...follow, behind: null } }))).toBeNull();
		expect(behind(machine({ follow: null }))).toBeNull();
	});
});

describe('deployment', () => {
	const run = job({ started_at: T - 100 * s, phase_started_at: T - 60 * s });
	const find: Find = (name) => ({ card: card(name, { running: run }), progress: progress() });

	test('is running while an ordered machine still has work, whatever failed before', () => {
		const d = deployment({
			waves: [
				{ name: null, hosts: [host('altar')], started_at: T - 300 * s, settled_at: T - 100 * s },
				{ name: null, hosts: [host('lab')], started_at: T - 100 * s, settled_at: null }
			],
			rows: [
				row('altar', { verdict: 'failed', job: finished(3, failed, T - 100 * s) }),
				row('lab', { wave: 1, verdict: 'running', job: run }),
				row('laptop', { wave: null, verdict: 'pending', job: null })
			]
		});
		const got = standing(d, find, T);
		expect(got).toMatchObject({ state: 'running', live: true, wave: 2 });
		expect(got.failed.map((r) => r.host)).toEqual(['altar']);
		expect(got.elapsed).toBe(160 * s);
		expect(got.running[0].reading.phase).toBe('building');
		expect(result(d, got)).toBe('running, wave 2 of 2');
		expect(story(d, got, T)).toEqual({
			before: 'running for ',
			clock: '2:40',
			after: ', now on lab, wave 2 of 2'
		});
	});

	test('that no machine has begun waits, and gives way to one under way', () => {
		const queued = job({ id: 5, state: { kind: 'queued' }, started_at: null });
		const next = deployment({
			ordered_at: T - 62 * s,
			settled_at: null,
			waves: [{ name: null, hosts: [host('lab')], started_at: T - 62 * s, settled_at: null }],
			rows: [row('lab', { verdict: 'waiting', job: queued })]
		});
		const got = standing(next, find, T);
		expect(got).toMatchObject({ state: 'waiting', live: true });
		expect(result(next, got)).toBe('waiting');
		expect(story(next, got, T)).toEqual({
			before: 'waiting on lab for ',
			clock: '1:02',
			after: ''
		});
		const under = deployment({ rows: [row('lab', { verdict: 'running', job: run })] });
		const stands = (d: DeploymentView) => standing(d, find, T);
		expect(foremost([next, under], stands)).toBe(under);
		expect(foremost([next, deployment()], stands)).toBe(next);
	});

	test('a machine that catches up later does not hold it open', () => {
		const d = deployment({
			settled_at: T - 10 * s,
			rows: [row('lab'), row('laptop', { wave: null, verdict: 'pending', job: null })]
		});
		expect(standing(d, find, T)).toMatchObject({ state: 'done', live: false, slowest: null });
	});

	test('an order replaced while its machine was away took none of the time', () => {
		const replaced: JobStateView = {
			kind: 'finished',
			outcome: { kind: 'superseded', by: 9 }
		};
		const away = job({ state: replaced, started_at: T, finished_at: T });
		const ran = finished(3, { kind: 'succeeded' }, T - 40_000 * s);
		const d = deployment({
			settled_at: T,
			rows: [row('lab', { job: ran }), row('oracle', { verdict: 'superseded', job: away })]
		});
		expect(standing(d, find, T).ended).toBe(ran.finished_at);
		expect(standing(d, find, T).elapsed).toBe(ran.finished_at! - ran.started_at!);
	});

	describe('whose machine went out of reach in the middle of its job', () => {
		const since = T - 40 * s;
		const link = { kind: 'unreachable', since, reason: { kind: 'failed', detail: '' } } as const;
		const away: Find = (name) => {
			const known = card(name, { running: run });
			return name === 'lab' ? { card: { ...known, link } } : { card: known, progress: progress() };
		};
		const lab = row('lab', { verdict: 'running', job: run });

		test('claims no progress, and gives way to one that does', () => {
			const d = deployment({ rows: [lab] });
			const got = standing(d, away, T);
			expect(got).toMatchObject({ state: 'unreachable', live: false, ended: null, slowest: null });
			expect(got.elapsed).toBe(60 * s);
			expect(result(d, got)).toBe('unreachable');
			expect(story(d, got, T).before).toBe('lost touch with lab just now');
			const under = deployment({ rows: [row('altar', { verdict: 'running', job: run })] });
			expect(foremost([d, under], (d) => standing(d, away, T))).toBe(under);
		});

		test('still runs where another machine is at it', () => {
			const altar = row('altar', { verdict: 'running', job: run });
			const got = standing(deployment({ rows: [lab, altar] }), away, T);
			expect(got).toMatchObject({ state: 'running', live: true });
			expect(got.running.map((r) => r.row.host)).toEqual(['altar']);
		});

		test('knows since when nobody heard, until the job is over', () => {
			expect(unheard(away('lab').card, run)).toBe(since);
			expect(unheard(away('lab').card, finished(61, failed, T))).toBeNull();
			expect(unheard(away('altar').card, run)).toBeNull();
		});
	});

	test('says how many machines failed', () => {
		const rows = [row('lab'), row('altar', { verdict: 'failed', job: finished(3, failed, T) })];
		const d = deployment({ settled_at: T, rows });
		const got = standing(d, find, T);
		expect(result(d, got)).toBe('1 of 2 failed');
		expect(story(d, got, T).before).toBe('failed on 1 of 2 machines just now, after ');
	});
});

test('a source is called by its commit, its tree or its number', () => {
	const commits = new Map([['2cbe6da7e5', commit('2cbe6da7e5', 'lab: move the llm router')]]);
	const git = (rev: string) => ({ kind: 'git', rev, git_ref: 'main' }) as const;
	expect(title(git('2cbe6da7e5'), commits)).toBe('lab: move the llm router');
	expect(title(git('91f0e2a623'), commits)).toBe('main 91f0e2a');
	const tree = { kind: 'snapshot', label: 'altar:~/nix-config', nar_hash: '' } as const;
	expect(title(tree, commits)).toBe('nix-config (working tree)');
	expect(kind('switch', { kind: 'generation', number: 4 })).toBe('rollback');
	expect([git('91f0e2a623'), tree, null].map(runs)).toEqual(['91f0e2a', 'a working tree', '']);
});

test('of many builds, what failed comes first, then what runs, then what took longest', () => {
	const build = (name: string, state: BuildSpan['state'], took: number | null): BuildSpan => ({
		name,
		state,
		started_at: T,
		ended_at: took === null ? null : T + took * s,
		line: 0
	});
	const builds = [
		build('dbus', 'built', 1),
		build('linux', 'built', 900),
		build('hugo', 'running', null),
		build('zfs', 'failed', 3)
	];
	expect(telling(builds, T + 60 * s).map((b) => b.name)).toEqual(['zfs', 'hugo', 'linux', 'dbus']);
	expect(builds[0].name).toBe('dbus');
});

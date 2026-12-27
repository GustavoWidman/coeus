/**
 * What a screen asks for beyond the fleet stream, checked as `parse.ts` checks the stream. The
 * screens that ask load it with them rather than with the app.
 */
import {
	bool,
	commit,
	deployment,
	host,
	job,
	list,
	none,
	nullable,
	num,
	obj,
	oneOf,
	optional,
	phase,
	reads,
	source,
	str,
	tagged
} from './parse.ts';
import type {
	BuildSpan,
	BuildStateView,
	CauseView,
	ControlOutcome,
	ControlReply,
	DeploymentDetail,
	DeploymentPage,
	DiffView,
	FleetChangeView,
	GenerationsView,
	GenerationView,
	JobPage,
	JobReport,
	LineKind,
	LogEvent,
	LogLine,
	LogPage,
	PackageChangeView
} from './types.ts';

const line = obj<LogLine>({
	at: num,
	kind: oneOf<LineKind>(
		'note',
		'phase',
		'fetch',
		'build',
		'output',
		'warning',
		'error',
		'done',
		'failed'
	),
	text: str,
	from: optional(nullable(str), null),
	detail: optional(bool, false)
});

const build = obj<BuildSpan>({
	name: str,
	state: oneOf<BuildStateView>('running', 'built', 'failed', 'stopped'),
	started_at: num,
	ended_at: nullable(num),
	line: num
});

const cause = obj<CauseView>({
	phase,
	title: str,
	why: nullable(str),
	package: nullable(str),
	exit_code: nullable(num),
	excerpt: list(str),
	line: nullable(num),
	blocked: list(str)
});

const report = obj<JobReport>({
	job,
	builds: list(build),
	downloads: obj({ paths: num, bytes: num }),
	cause: nullable(cause),
	phase_lines: list(num),
	lines: num
});

const change = { name: str, before: list(str), after: list(str), size_delta: num };

export const parseReport = reads(report, 'report');

export const parseLogPage = reads(
	obj<LogPage>({ lines: list(line), next: num, live: bool }),
	'page'
);

export const parseLogEvent = reads(
	tagged<LogEvent>({
		lines: obj({ lines: list(line), next: num }),
		report: obj({ report }),
		ended: none,
		expired: none
	}),
	'event'
);

export const parseDiff = reads(
	obj<DiffView>({ changes: list(obj<PackageChangeView>(change)) }),
	'diff'
);

export const parseJobs = reads(obj<JobPage>({ jobs: list(job), more: bool }), 'jobs');

export const parseGenerations = reads(
	obj<GenerationsView>({
		generations: list(
			obj<GenerationView>({
				number: num,
				toplevel: str,
				created_at: num,
				current: bool,
				booted: bool,
				source: nullable(source)
			})
		)
	}),
	'generations'
);

export const parseDeployments = reads(
	obj<DeploymentPage>({ deployments: list(deployment), commits: list(commit), more: bool }),
	'deployments'
);

export const parseDeployment = reads(
	obj<DeploymentDetail>({
		deployment,
		commits: list(commit),
		changes: list(obj<FleetChangeView>({ ...change, hosts: list(host) }))
	}),
	'deployment'
);

export const parseReply = reads(
	obj<ControlReply>({
		results: list(
			obj({
				host,
				outcome: tagged<ControlOutcome>({
					started: obj({ job: num }),
					queued: obj({ job: num, behind: num }),
					withdrawn: obj({ job: num }),
					stopping: obj({ job: num }),
					too_late: obj({ job: num }),
					nothing: none,
					looked_up: obj({ rev: str }),
					rebooting: none,
					frozen: obj({ until: num }),
					thawed: none,
					refused: obj({ detail: str }),
					unreachable: obj({ detail: str })
				})
			})
		)
	}),
	'reply'
);

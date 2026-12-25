/** What the server keeps of the fleet beyond its stream. */
import { fleet } from '#lib/stream/fleet.svelte.ts';
import {
	parseDeployment,
	parseDeployments,
	parseDiff,
	parseGenerations,
	parseJobs,
	parseReport
} from '#lib/wire/parse-more.ts';
import type { DeploymentPage, DeploymentView, JobCard, JobPage } from '#lib/wire/types.ts';
import { api } from './get.ts';
import { keeper, Pages } from './kept.svelte.ts';

export const deployment = keeper(
	(order: string) => api('deployments', order),
	parseDeployment,
	(d) => fleet.learn(d.commits)
);

export const generations = keeper(
	(host: string) => api('machines', host, 'generations'),
	parseGenerations
);

export const diff = keeper(
	(host: string, job: number) => `${api('machines', host, 'jobs', job)}/diff`,
	parseDiff
);

/** what the log of a job that is over says of it */
export const report = keeper(
	(host: string, job: number) => api('machines', host, 'jobs', job),
	parseReport
);

const PAGE = 30;

/** every deployment, and with it those older than the stream carries */
export const older = new Pages<DeploymentView, DeploymentPage>(
	(last) => `/api/deployments?limit=${PAGE}${last ? `&before=${last.ordered_at}` : ''}`,
	parseDeployments,
	(page) => {
		fleet.learn(page.commits);
		return page.deployments;
	},
	(d) => d.order
);

const jobs = new Map<string, Pages<JobCard, JobPage>>();

/** a machine's finished jobs, and with them those older than its card carries */
export function olderJobs(host: string) {
	let known = jobs.get(host);
	if (!known) {
		known = new Pages<JobCard, JobPage>(
			(last) => `${api('machines', host, 'jobs')}?limit=${PAGE}${last ? `&before=${last.id}` : ''}`,
			parseJobs,
			(page) => page.jobs,
			(j) => j.id
		);
		jobs.set(host, known);
	}
	return known;
}

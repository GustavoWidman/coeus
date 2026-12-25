/** What was deployed and who asked for it, in words. */
import type { ActionView, CommitView, OriginView, SourceView } from '#lib/wire/types.ts';
import { short } from './format.ts';

export type Commits = ReadonlyMap<string, CommitView>;

/** what a source is called: its commit's subject where that is known */
export function title(source: SourceView, commits: Commits): string {
	switch (source.kind) {
		case 'git':
			return (
				commits.get(source.rev)?.subject ?? `${source.git_ref ?? 'commit'} ${short(source.rev)}`
			);
		case 'snapshot':
			return `${source.label.split(/[:/]/).at(-1)} (working tree)`;
		case 'generation':
			return `generation ${source.number}`;
	}
}

/** what a machine runs, in as little room as there is, or nothing while nobody knows */
export function runs(source: SourceView | null | undefined): string {
	switch (source?.kind) {
		case 'git':
			return short(source.rev);
		case 'snapshot':
			return 'a working tree';
		case 'generation':
			return `generation ${source.number}`;
		default:
			return '';
	}
}

export function origin(o: OriginView): string {
	switch (o.kind) {
		case 'github':
			return `the ${o.workflow} workflow on github`;
		case 'user':
			return `${o.user} on ${o.host}`;
		case 'follow':
			return 'the machine itself';
	}
}

/** who placed an order, in a word */
export function by(o: OriginView): string {
	switch (o.kind) {
		case 'github':
			return 'github';
		case 'user':
			return o.user;
		case 'follow':
			return 'itself';
	}
}

/** whether an action changes the machine; a build is only a preview */
export const changes = (action: ActionView) => action !== 'build';

/** what an order is, by its action */
export function kind(action: ActionView, source: SourceView): string {
	if (source.kind === 'generation') return 'rollback';
	switch (action) {
		case 'switch':
			return 'deploy';
		case 'boot':
			return 'deploy at next boot';
		case 'test':
			return 'test';
		case 'build':
			return 'preview';
	}
}

/** the ref and commit a source names, for the line under a title */
export function pin(source: SourceView): string {
	if (source.kind !== 'git') return '';
	return source.git_ref ? `${source.git_ref} ${short(source.rev)}` : short(source.rev);
}

/** the ref and commit, where the title does not say them already */
export const also = (source: SourceView, commits: Commits): string =>
	source.kind === 'git' && commits.has(source.rev) ? pin(source) : '';

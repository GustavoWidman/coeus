/** The app's screens as paths. A path that names no screen is the fleet's. */

export type Route =
	| { screen: 'fleet' }
	| { screen: 'deployments' }
	| { screen: 'deployment'; order: string }
	| { screen: 'machine'; host: string }
	/** `line` opens the job's log there; an address counts lines from 1, as the log shows them */
	| { screen: 'job'; host: string; job: number; line?: number }
	| { screen: 'settings' }
	| { screen: 'signin' };

export type Screen = Route['screen'];

const patterns: [RegExp, (...params: string[]) => Route][] = [
	[/^\/$/, () => ({ screen: 'fleet' })],
	[/^\/deployments$/, () => ({ screen: 'deployments' })],
	[/^\/deployments\/([^/]+)$/, (order) => ({ screen: 'deployment', order })],
	[/^\/machines\/([^/]+)$/, (host) => ({ screen: 'machine', host })],
	[/^\/machines\/([^/]+)\/jobs\/(\d+)$/, (host, id) => ({ screen: 'job', host, job: +id })],
	[/^\/(?:settings|device)$/, () => ({ screen: 'settings' })],
	[/^\/signin$/, () => ({ screen: 'signin' })]
];

/** the screen `path` names, its fragment included */
export function parse(path: string): Route | null {
	const [plain, fragment] = path.split('#');
	const at = plain.split('?')[0].replace(/(.)\/$/, '$1');
	for (const [pattern, route] of patterns) {
		const m = pattern.exec(at);
		if (!m) continue;
		try {
			const found = route(...m.slice(1).map(decodeURIComponent));
			const line = /^L([1-9]\d*)$/.exec(fragment ?? '');
			return found.screen === 'job' && line ? { ...found, line: +line[1] - 1 } : found;
		} catch {
			return null;
		}
	}
	return null;
}

export function href(route: Route): string {
	const e = encodeURIComponent;
	switch (route.screen) {
		case 'fleet':
			return '/';
		case 'deployment':
			return `/deployments/${e(route.order)}`;
		case 'machine':
			return `/machines/${e(route.host)}`;
		case 'job': {
			const line = route.line === undefined ? '' : `#L${route.line + 1}`;
			return `/machines/${e(route.host)}/jobs/${route.job}${line}`;
		}
		default:
			return `/${route.screen}`;
	}
}

/** what a screen is about, which stays the same as it goes from one of its lines to another */
export const about = (route: Route) =>
	href(route.screen === 'job' ? { ...route, line: undefined } : route);

/** what a way back to a screen is called */
export function name(route: Route): string {
	switch (route.screen) {
		case 'machine':
			return route.host;
		case 'job':
			return `job ${route.job}`;
		default:
			return route.screen;
	}
}

/** the screen a screen belongs under, for a way back when none was taken to it */
export function parent(route: Route): Route | null {
	switch (route.screen) {
		case 'deployment':
			return { screen: 'deployments' };
		case 'machine':
			return { screen: 'fleet' };
		case 'job':
			return { screen: 'machine', host: route.host };
		default:
			return null;
	}
}

/** the tab a screen is under, on a phone and beside the page */
export function tab(route: Route): 'fleet' | 'deployments' | 'settings' {
	switch (route.screen) {
		case 'deployments':
		case 'deployment':
			return 'deployments';
		case 'settings':
			return 'settings';
		default:
			return 'fleet';
	}
}

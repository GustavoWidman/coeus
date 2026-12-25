/**
 * Where the app is, kept in the browser's own history, one entry a screen, so the browser's
 * back, a swipe from the edge and the app's way back are the same thing. The page scrolls as
 * any page does; how far each entry was scrolled is remembered here, since the browser would
 * restore it before the screen it belongs to is drawn.
 */
import { tick } from 'svelte';
import { reduced } from '#lib/motion/reduced.ts';
import { about, href, name, parent, parse, type Route, type Screen } from './routes.ts';

interface Entry {
	key: string;
	/** how many of the app's own entries lie under this one */
	depth: number;
	/** what the screen under it is called */
	back: string | null;
}

export type Move = 'load' | 'push' | 'back' | 'swap';

const FLEET: Route = { screen: 'fleet' };
const here = () => parse(location.pathname + location.hash);
const fresh = () => crypto.randomUUID().slice(0, 8);
const entry = () => history.state as Entry | null;

/** brings in the code of a screen before it is shown */
let ready: (screen: Screen) => Promise<unknown> | undefined = () => undefined;
export const loads = (load: typeof ready) => (ready = load);

function open(): Route {
	history.scrollRestoration = 'manual';
	const route = here();
	const state: Entry = entry() ?? { key: fresh(), depth: 0, back: null };
	history.replaceState(state, '', route ? undefined : '/');
	return route ?? FLEET;
}

let route = $state.raw(open());
let at = $state.raw(entry()!);
const scrolled = new Map<string, number>();
/** counts moves, so one that waits for code gives way to a later one */
let moves = 0;

const phone = matchMedia('(max-width: 820px)');

async function show(next: Route, state: Entry, move: Move, drawn = false) {
	const mine = ++moves;
	await ready(next.screen);
	if (mine !== moves) return;

	const draw = async () => {
		const same = about(route) === about(next);
		route = next;
		at = state;
		await tick();
		// the screen goes to another of its own lines by itself
		if (same && move !== 'back') return;
		scrollTo({ top: move === 'back' ? (scrolled.get(state.key) ?? 0) : 0, behavior: 'instant' });
	};
	const slides = (move === 'push' || move === 'back') && phone.matches && !drawn && !reduced();
	if (!slides || !document.startViewTransition) return draw();
	document.documentElement.dataset.move = move;
	const { finished } = document.startViewTransition(draw);
	await finished.catch(() => {});
	if (mine === moves) delete document.documentElement.dataset.move;
}

/** the one screen there is while the others would have nothing to show */
let only: Route | null = null;

/** keeps the app at one screen, whatever asks for another, until told `null` */
export function confine(to: Route | null) {
	only = to;
	if (to) go(to);
}

export function go(next: Route, { replace = false }: { replace?: boolean } = {}) {
	if (only) [next, replace] = [only, true];
	const path = href(next);
	if (path === location.pathname + location.hash) {
		scrollTo({ top: 0, behavior: reduced() ? 'instant' : 'smooth' });
		return;
	}
	scrolled.set(at.key, scrollY);
	const state: Entry = replace
		? { ...at, key: fresh() }
		: { key: fresh(), depth: at.depth + 1, back: name(route) };
	if (replace) history.replaceState(state, '', path);
	else history.pushState(state, '', path);
	void show(next, state, replace || !parent(next) ? 'swap' : 'push');
}

/** to the screen this one was opened from, or the one it belongs under */
export function back() {
	const up = parent(route);
	if (at.depth > 0) history.back();
	else if (up) go(up, { replace: true });
}

/** names the line of a log picked in the address, so the address can be handed on */
export function mark(line: number | null) {
	if (route.screen !== 'job') return;
	history.replaceState(history.state, '', href({ ...route, line: line ?? undefined }));
}

addEventListener('popstate', (event) => {
	scrolled.set(at.key, scrollY);
	const state: Entry = event.state ?? { key: fresh(), depth: 0, back: null };
	const move = state.depth < at.depth ? 'back' : 'push';
	const swiped = (event as PopStateEvent & { hasUAVisualTransition?: boolean })
		.hasUAVisualTransition;
	if (only) history.replaceState(state, '', href(only));
	const next = here() ?? FLEET;
	void show(next, state, parent(move === 'back' ? route : next) ? move : 'swap', swiped);
});

// a plain click on a link to one of the app's screens goes there without loading a page
addEventListener('click', (event) => {
	if (event.defaultPrevented || event.button !== 0) return;
	if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
	const a = event.target instanceof Element && event.target.closest('a[href]');
	if (!(a instanceof HTMLAnchorElement) || a.target || a.hasAttribute('download')) return;
	const next = a.origin === location.origin && parse(a.pathname + a.hash);
	if (!next) return;
	event.preventDefault();
	go(next);
});

export const nav = {
	get route() {
		return route;
	},
	/** what the way back from here is called, or null where there is none */
	get back() {
		const up = parent(route);
		return up && (at.depth > 0 && at.back ? at.back : name(up));
	},
	/** the entry was open before, so its page stands where it was left */
	get returned() {
		return scrolled.has(at.key);
	}
};

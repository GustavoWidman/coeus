/**
 * Takes in a new build of the app. It installs in the background and takes over while the page
 * is hidden, so nothing changes under a person's hands; a page the server no longer speaks to
 * takes it at once.
 */
const RELOADED = 'coeus-reloaded';
/** a build that does not cure what it was reloaded for must not reload forever */
const APART = 60_000;
const MISSED = 'coeus-missed';
/** the longest a page without all its files waits before it asks for them again */
const PATIENCE = 30_000;

let registration: ServiceWorkerRegistration | null = null;
let must = false;
/** the files of the build this page runs are gone, so it goes on only as long as it is looked at */
let replaced = false;

function reload() {
	try {
		if (Date.now() - Number(sessionStorage.getItem(RELOADED) ?? 0) < APART) return;
		sessionStorage.setItem(RELOADED, String(Date.now()));
	} catch {
		return;
	}
	location.reload();
}

/** how long to wait before the `n`th reload in a row: none at first, then ever longer */
export const wait = (n: number) => Math.min(500 * n, PATIENCE);

let missed = false;

/**
 * A file of this build is not there. Either the page is older than the build the server has,
 * or a deploy is going round and the file was asked of a host with another build than the
 * page's. A later load finds every file with one that has them.
 */
export function missing() {
	if (missed) return;
	missed = true;
	let n = 0;
	try {
		const last = JSON.parse(sessionStorage.getItem(MISSED) ?? 'null');
		if (last && Date.now() - last.at < 2 * PATIENCE) n = last.n + 1;
		sessionStorage.setItem(MISSED, JSON.stringify({ n, at: Date.now() }));
	} catch {
		// nothing counts the reloads, so none may come soon
		n = Infinity;
	}
	setTimeout(async () => {
		// safari remembers through a reload that a script was missing, until it is asked for as
		// something else
		const files = document.querySelectorAll<HTMLLinkElement>('link[rel=modulepreload]');
		await Promise.allSettled([...files].map((f) => fetch(f.href)));
		location.reload();
	}, wait(n));
}

function take() {
	if (must || document.hidden) registration?.waiting?.postMessage('take-over');
}

/** the server's messages are not the ones this build reads */
export async function outdated() {
	if (must) return;
	must = true;
	if (!registration) return reload();
	take();
	await registration.update().catch(() => {});
	// without a newer build the page itself is what is old, as after a cache was cleared
	if (!registration.installing && !registration.waiting) reload();
}

export async function watch() {
	if (!('serviceWorker' in navigator)) return;
	const { serviceWorker } = navigator;
	// the first worker a page gets takes over too, and changes nothing
	const had = !!serviceWorker.controller;
	// another window may have let it take over, under this one's hands
	serviceWorker.addEventListener('controllerchange', () => {
		replaced = had;
		if (replaced && (must || document.hidden)) reload();
	});
	const found = await serviceWorker.register('/service-worker.js').catch(() => null);
	if (!found) return;
	registration = found;
	found.addEventListener('updatefound', () => {
		const next = found.installing;
		next?.addEventListener('statechange', () => next.state === 'installed' && take());
	});
	take();
	document.addEventListener('visibilitychange', () => {
		// a Home Screen app can stay open for days without a launch that would look
		if (document.hidden) replaced ? reload() : take();
		else found.update().catch(() => {});
	});
}

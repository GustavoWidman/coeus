/**
 * Takes in a new build of the app. It installs in the background and takes over while the page
 * is hidden, so nothing changes under a person's hands; a page the server no longer speaks to
 * takes it at once.
 */
const RELOADED = 'coeus-reloaded';
/** a build that does not cure what it was reloaded for must not reload forever */
const APART = 60_000;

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
	// a build's files are gone from the server once the next one is there
	addEventListener('vite:preloadError', reload);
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

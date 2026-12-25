/**
 * The fleet's lifetime in the page: the kept fleet first, then the stream, which signs each
 * request with this device's session. A refused session sends the page to sign in and waits
 * there until it does; a session past a day old renews itself in the background whenever the
 * page shows.
 */
import { device, due } from '#lib/auth/device.ts';
import { confine } from '#lib/nav/router.svelte.ts';
import { now } from '#lib/time/now.svelte.ts';
import { outdated } from '#lib/update.ts';
import { connect } from './client.ts';
import { fleet } from './fleet.svelte.ts';
import { keep, load } from './kept.ts';

const changed = keep(() => (fleet.cached ? null : fleet.snapshot()));

load().then((kept) => {
	if (kept && fleet.restore(kept.snapshot, kept.savedAt)) now.stop(kept.savedAt);
});

/** the session the stream was last asked for with */
let token: string | undefined;

connect('/api/stream', {
	events(events) {
		for (const e of events) if (e.kind === 'snapshot') now.tell(e.now);
		fleet.apply(events);
		now.go();
		changed();
	},
	link(state, status) {
		fleet.setLink(state, status);
		if (state !== 'live') now.stop();
		else if (!fleet.cached) now.go();
	},
	async sign(path) {
		const headers = await device.headers('GET', path);
		token = headers.authorization?.split(' ')[1];
		return headers;
	},
	async refused() {
		if (await device.end(token)) return;
		confine({ screen: 'signin' });
		await device.signedIn();
		confine(null);
	},
	outdated: () => void outdated()
});

async function renew() {
	const session = await device.session();
	if (!session || !due(session, Date.now())) return;
	await (await import('#lib/auth/signin.ts')).renew();
	const next = await device.session();
	// the stream goes on with the session it began with, and tells of no other
	if (next && next !== session) fleet.viewer = next.viewer;
}

renew();
document.addEventListener('visibilitychange', () => document.hidden || renew());

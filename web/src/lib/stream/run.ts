/**
 * The fleet's lifetime in the page: the kept fleet first, then the stream, which signs each
 * request with this device's session. A refused session sends the page to sign in and waits
 * there until it does; a session past a day old renews itself in the background whenever the
 * page shows.
 */
import { device, due } from '#lib/auth/device.ts';
import { go } from '#lib/nav/router.svelte.ts';
import { now } from '#lib/time/now.svelte.ts';
import { outdated } from '#lib/update.ts';
import { connect } from './client.ts';
import { fleet } from './fleet.svelte.ts';
import { keep, load } from './kept.ts';

const changed = keep(() => (fleet.cached ? null : fleet.snapshot()));

load().then((kept) => kept && fleet.restore(kept.snapshot, kept.savedAt));

connect('/api/stream', {
	events(events) {
		for (const e of events) if (e.kind === 'snapshot') now.tell(e.now);
		fleet.apply(events);
		changed();
	},
	link: (state, status) => fleet.setLink(state, status),
	sign: (path) => device.headers('GET', path),
	async refused() {
		await device.end();
		go({ screen: 'signin' }, { replace: true });
		await device.signedIn();
	},
	outdated: () => void outdated()
});

async function renew() {
	const session = await device.session();
	if (session && due(session, Date.now())) (await import('#lib/auth/signin.ts')).renew();
}

renew();
document.addEventListener('visibilitychange', () => document.hidden || renew());

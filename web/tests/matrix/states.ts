/**
 * Every state the dashboard can show, as data: where the simulated fleet's clock stands, which
 * page is open, what the network answers instead of the server, and what a person does before
 * the screenshot. `scripts/matrix.ts` runs each state in every variant below.
 *
 * Times are seconds on `coeus web --fixture instrument`'s timeline, which runs 108.2 s:
 *
 *   0     lab builds #61 (wave 2 of main@2cbe6da), #62 queued behind it; desktop-nixos failed
 *         #88 in wave 2; laptop-mac asleep; oracle-1 needs a reboot, oracle-2 a boot
 *   29.5  #61 activating, 33 verifying, 36 succeeded
 *   37.5  wave 3: altar runs #43 until 61; lab runs #62 (fetching 38, evaluating 41.5,
 *         building 47, activating 50.5, verifying 53, done 55)
 *   61    the rollout settles with laptop-mac pending
 *   67    laptop-mac wakes and catches up with #37 (building 80.5, done 94.5)
 *
 * Its past holds lab's #45, whose log runs to 19,548 lines, and two previews that do not build.
 */
import type { PushStub } from './push.ts';

export type Screen =
	| 'fleet'
	| 'deployments'
	| 'deployment'
	| 'machine'
	| 'job'
	| 'orders'
	| 'settings'
	| 'signin'
	| 'down';
export type Theme = 'light' | 'dark';
export type Viewport = 'phone' | 'desktop';
export type Motion = 'full' | 'reduced';
export type Engine = 'chromium' | 'webkit';

/** An answer the page gets instead of the server's, for requests whose URL matches the glob. */
export type Net =
	| { url: string; hold: true }
	| { url: string; abort: true }
	| {
			url: string;
			status: number;
			headers?: Record<string, string>;
			body?: string;
			/** the body is this file of the built app */
			file?: string;
	  };

/** A change to what the server streams, for states the simulated fleet never reaches. */
export type Rewrite =
	/** merged into the machine's card wherever the stream carries it */
	| { machine: string; set: Record<string, unknown> }
	| { deployments: 'none' }
	/** as from daemons too old to tell how loaded they are */
	| { vitals: 'none' };

/** Something a person does. A selector is Playwright's, and the first match is meant. */
export type Step =
	| { click: string }
	/** presses for this long, and lets go */
	| { hold: string; ms: number }
	| { fill: string; text: string }
	| { select: string; value: string }
	/** a key, or a chord as `Control+k` */
	| { press: string }
	/** scrolls the page to this many pixels from its top */
	| { scroll: number }
	/** runs the fleet's clock this many seconds, then holds it */
	| { advance: number }
	| { reload: true }
	| { net: Net }
	/** the server answers requests matching this glob again */
	| { restore: string }
	| { wait: number };

export interface State {
	screen: Screen;
	name: string;
	/** the page opened */
	path: string;
	/** where the fleet's clock stands for the screenshot */
	t: number;
	/** where a 10 s window of live updates starts; states where nothing moves have none */
	live?: number;
	/** the one viewport that has this state */
	only?: Viewport;
	net?: Net[];
	rewrite?: Rewrite[];
	/** what the browser says about notifications; without it, what the browser itself says */
	push?: PushStub;
	/** what it says about reaching the tailnet; without it, what the browser itself says */
	access?: PermissionState;
	steps?: Step[];
}

export interface Cell {
	id: string;
	state: State;
	theme: Theme;
	viewport: Viewport;
	motion: Motion;
}

const ROLLOUT = '2d2eef4459f7ebbf';
const SNAPSHOT = '7fb4af20b514a4a9';

const STREAM = '**/api/stream';
const API = '**/api/**';
const CONTROL = '**/control?*';
const hold = (url: string): Net => ({ url, hold: true });
const down: Net = { url: API, status: 530, body: '' };
/** the page the offline Worker, or the service worker's copy of it, serves in place of the app */
const offlinePage: Net = {
	url: '**/',
	status: 503,
	headers: { 'content-type': 'text/html; charset=utf-8', 'coeus-offline': '1' },
	file: 'offline.html'
};

// Signing in. A simulated fleet that lets anyone read it offers no sign-in address, so these
// answer for one: lab's, on the tailnet.
const START = 1_794_927_600_000;
const LAB = 'https://lab.tail0000.ts.net:45730';
const cors = { 'access-control-allow-origin': '*' };
const json = { ...cors, 'content-type': 'application/json' };
const hello = (control: boolean, signin: string[] = []): Net => ({
	url: '**/api/hello',
	status: 200,
	headers: json,
	body: JSON.stringify({ signin, build: '', schema: 2, control })
});
const signin = hello(false, [LAB]);
const ping: Record<'up' | 'off', Net> = {
	up: { url: '**/auth/ping', status: 204, headers: cors },
	off: { url: '**/auth/ping', abort: true }
};
const claims = btoa(JSON.stringify({ v: 1, iat: START, exp: START + 7 * 864e5 }));
const session: Record<'ok' | 'refused', Net> = {
	ok: {
		url: '**/auth/session',
		status: 200,
		headers: json,
		body: JSON.stringify({
			token: `v1.${claims.replace(/=+$/, '')}.mac`,
			viewer: { login: 'gustavo@github', device: 'iphone', expires_at: START + 7 * 864e5 }
		})
	},
	refused: {
		url: '**/auth/session',
		status: 403,
		headers: cors,
		body: 'the tailnet policy grants no access'
	}
};

// Notifications. The simulated fleet's `/api/push` answers its key and one subscription
// (src/web/fixture/mod.rs); these are the subscriptions the browser holds.
const PUSH_KEY =
	'BBgqG0VbQAPnBlmSzWD_uRkfTJJ7rNkfZc3HbxlUfhd8DBhqYt_DqIxDFK71gxU01Umj-1CqpRCOP0NQP_4183g';
const ROTATED =
	'BA1MWds1hwEBqXBwJs858BCz2aokDANojOcDnn2RKAF5Nrm3n4dfeOldxakyl-dkpJKNGN7MFrjh3_yENprVJdI';
const LISTED = 'https://web.push.apple.com/QGxfixture-iphone';
const NEW = 'https://web.push.apple.com/QGx7dK2v_AfMzW1u0oPq3RjLhXbc9TnY4eSgUiVoNw8yH5kZ';
const push = {
	off: { permission: 'default', subscription: null, subscribe: { endpoint: NEW } },
	asking: { permission: 'default', subscription: null, subscribe: 'hold' },
	denied: { permission: 'denied', subscription: null, subscribe: 'hold' },
	install: {
		supported: false,
		ios: true,
		permission: 'default',
		subscription: null,
		subscribe: 'hold'
	},
	uncommitted: {
		permission: 'granted',
		subscription: { endpoint: NEW, key: PUSH_KEY },
		subscribe: { endpoint: NEW }
	},
	on: {
		permission: 'granted',
		subscription: { endpoint: LISTED, key: PUSH_KEY },
		subscribe: { endpoint: LISTED }
	},
	// made under a key the fleet no longer sends with, so the app subscribes again
	rotated: {
		permission: 'granted',
		subscription: { endpoint: LISTED, key: ROTATED },
		subscribe: { endpoint: NEW }
	}
} satisfies Record<string, PushStub>;

const fleet = (name: string, t: number, extra: Partial<State> = {}): State => ({
	screen: 'fleet',
	name,
	path: '/',
	t,
	...extra
});

const deployments = (name: string, extra: Partial<State> = {}): State => ({
	screen: 'deployments',
	name,
	path: '/deployments',
	t: 10,
	...extra
});

const deployment = (name: string, order: string, t: number, extra: Partial<State> = {}): State => ({
	screen: 'deployment',
	name,
	path: `/deployments/${order}`,
	t,
	...extra
});

const machine = (name: string, host: string, t: number, extra: Partial<State> = {}): State => ({
	screen: 'machine',
	name,
	path: `/machines/${host}`,
	t,
	...extra
});

const job = (name: string, host: string, id: number, extra: Partial<State> = {}): State => ({
	screen: 'job',
	name,
	path: `/machines/${host}/jobs/${id}`,
	t: 10,
	...extra
});

/** the sheet that deploys, open over the fleet with everything at rest */
const sheet = (name: string, steps: Step[] = [], extra: Partial<State> = {}): State => ({
	screen: 'orders',
	name,
	path: '/',
	t: 100,
	steps: [{ click: 'main .acts .btn:text-is("deploy"):visible, .bar .btn:visible' }, ...steps],
	...extra
});

const settings = (name: string, stub: PushStub | undefined, extra: Partial<State> = {}): State => ({
	screen: 'settings',
	name,
	path: '/settings',
	t: 100,
	push: stub,
	...extra
});

const unreachable = (reason: Record<string, string>): Rewrite => ({
	machine: 'oracle-2',
	set: { link: { kind: 'unreachable', since: START - 40_000, reason } }
});

const frozen = (machine: string, set: Record<string, unknown> = {}): Rewrite => ({
	machine,
	set: {
		...set,
		state: {
			frozen: {
				by: { kind: 'user', user: 'gustavo', host: 'altar' },
				reason: 'benchmarks until the morning',
				since: START - 5 * 36e5,
				until: START + 11 * 36e5
			}
		}
	}
});

export const STATES: State[] = [
	// fleet
	fleet('cold', 0, { net: [hold(STREAM)] }),
	fleet('cached connecting', 0, {
		steps: [{ wait: 1000 }, { net: hold(STREAM) }, { reload: true }, { wait: 500 }]
	}),
	fleet('idle', 100),
	fleet('building', 10, { live: 10 }),
	fleet('job finishing', 36.2, { live: 33 }),
	fleet('machine waking', 67.2, { live: 64 }),
	fleet('wave advancing', 37.6, { live: 35 }),
	fleet('deploy done', 61.2, { live: 58 }),
	fleet('machine unreachable', 10, {
		rewrite: [unreachable({ kind: 'failed', detail: 'connection timed out' })]
	}),
	fleet('machine frozen', 100, { rewrite: [frozen('altar')] }),
	fleet('no deployment', 100, { rewrite: [{ deployments: 'none' }] }),
	fleet('no vitals', 10, { rewrite: [{ vitals: 'none' }] }),
	fleet('reads only', 10, { net: [hello(false)] }),
	fleet('scrolled', 10, { steps: [{ scroll: 700 }] }),
	fleet('finding', 10, { only: 'desktop', steps: [{ press: 'Control+k' }] }),
	fleet('finding nothing', 10, {
		only: 'desktop',
		steps: [{ press: 'Control+k' }, { fill: '[role=combobox]', text: 'zzz' }]
	}),

	// every deployment
	deployments('all'),
	deployments('previews', { steps: [{ click: 'role=radio[name="previews"]' }] }),
	deployments('none fits', {
		steps: [
			{ click: 'role=radio[name="previews"]' },
			{ select: '.pick select', value: 'rolled back' }
		]
	}),
	deployments('older ones unread', {
		net: [{ url: '**/api/deployments?*', status: 503, body: '' }],
		steps: [{ scroll: 1e5 }]
	}),

	// one deployment
	deployment('one machine running', SNAPSHOT, 44, { live: 42 }),
	deployment('mid-rollout with a failure', ROLLOUT, 10, { live: 10 }),
	deployment('all done', ROLLOUT, 95),
	deployment('pending catch-up', ROLLOUT, 62),
	deployment('passing a frozen machine by', ROLLOUT, 62, {
		rewrite: [frozen('laptop-mac', { link: { kind: 'connected' } })]
	}),
	deployment('reading', '0000000000000000', 10, { net: [hold('**/api/deployments/*')] }),
	deployment('forgotten', '0000000000000000', 10),

	// machine
	machine('preparing', 'lab', 37.6, { live: 37.5 }),
	machine('fetching', 'lab', 39, { live: 38 }),
	machine('evaluating', 'lab', 44, { live: 42 }),
	machine('building', 'lab', 10, { live: 10 }),
	machine('activating', 'lab', 30, { live: 29.5 }),
	machine('verifying', 'lab', 34, { live: 33 }),
	machine('queued next', 'laptop-mac', 67.5),
	machine('idle', 'altar', 10),
	machine('asleep', 'laptop-mac', 10),
	machine('failed', 'desktop-nixos', 10),
	machine('refused', 'oracle-2', 10, {
		rewrite: [unreachable({ kind: 'refused', detail: 'this key may not watch' })]
	}),
	machine('follow paused', 'altar', 10, {
		rewrite: [
			{
				machine: 'altar',
				set: { state: { follow: { paused: true } } }
			}
		]
	}),
	machine('frozen', 'oracle-1', 10, { rewrite: [frozen('oracle-1')] }),
	machine('pending boot', 'oracle-2', 10),
	machine('reboot required', 'oracle-1', 10),
	machine('older generations', 'lab', 10, {
		steps: [{ click: 'button:has-text("generations")' }, { scroll: 1e5 }]
	}),
	machine('unknown', 'nowhere', 10),

	// job
	job('following', 'lab', 61, { live: 10, steps: [{ scroll: 1e5 }] }),
	job('read from the top', 'lab', 61),
	job('done', 'lab', 60),
	job('failed', 'desktop-nixos', 88),
	job('failed, at the error', 'desktop-nixos', 88, {
		steps: [{ click: '.dock .btn, .tools .btn:has-text("error")' }]
	}),
	job('searched', 'desktop-nixos', 88, {
		only: 'desktop',
		steps: [{ fill: 'input[type=search]', text: 'zfs' }]
	}),
	job('searched', 'desktop-nixos', 88, {
		only: 'phone',
		steps: [
			{ click: 'role=button[name="search the log"]' },
			{ fill: 'input[type=search]', text: 'zfs' }
		]
	}),
	job('what to show', 'lab', 61, {
		only: 'phone',
		steps: [{ click: 'role=button[name="what to show"]' }]
	}),
	job('one line', 'desktop-nixos', 88, { path: '/machines/desktop-nixos/jobs/88#L34' }),
	job('waiting', 'lab', 62),
	job('long log', 'lab', 45, { steps: [{ scroll: 2e5 }] }),
	job('unread', 'lab', 60, {
		net: [{ url: '**/api/machines/*/jobs/**', status: 502, body: 'lab did not answer' }]
	}),
	job('forgotten', 'lab', 3),

	// orders
	sheet('what to deploy'),
	sheet('another branch', [{ select: 'dialog select', value: '…' }]),
	sheet('previewing one machine', [
		{ click: 'dialog fieldset button' },
		{ click: 'dialog fieldset label:has-text("lab")' },
		{ click: 'dialog >> role=radio[name="preview"]' }
	]),
	sheet('one machine frozen', [], { rewrite: [frozen('altar')] }),
	sheet('sending', [{ net: hold(CONTROL) }, { click: 'dialog footer .btn' }, { wait: 300 }]),
	sheet('not sent', [
		{ net: { url: CONTROL, status: 503, body: 'no machine answers' } },
		{ click: 'dialog footer .btn' },
		// until the button offers it again
		{ wait: 3500 }
	]),
	{
		screen: 'orders',
		name: 'rebooting',
		path: '/machines/oracle-1',
		t: 10,
		steps: [
			{ scroll: 1e5 },
			{ hold: '[data-act="reboot oracle-1"]', ms: 1000 },
			// until its note has gone
			{ wait: 4500 },
			{ scroll: 0 }
		]
	},
	{
		screen: 'orders',
		name: 'freezing',
		path: '/machines/altar',
		t: 10,
		steps: [{ click: 'button:text-is("freeze altar")' }]
	},

	// settings
	settings('no push', push.off, { net: [{ url: '**/api/push', status: 404, body: '' }] }),
	settings('Safari tab', push.install),
	settings('off', push.off),
	settings('asking', push.asking, { steps: [{ click: 'text="turn on"' }] }),
	settings('denied', push.denied),
	settings('not in the list', push.uncommitted),
	settings('on', push.on),
	settings('changed', push.rotated),
	settings('turned off', push.on, { steps: [{ click: 'text="turn off"' }] }),
	settings('list unreadable', push.on, {
		net: [{ url: '**/api/push', status: 503, body: 'the subscription list could not be read' }]
	}),
	settings('takes no orders', push.on, { net: [hello(false)] }),

	// sign-in
	{
		screen: 'signin',
		name: 'off the tailnet',
		path: '/signin',
		t: 10,
		net: [signin, ping.off],
		steps: [{ wait: 500 }]
	},
	{
		screen: 'signin',
		name: 'kept off by the browser',
		path: '/signin',
		t: 10,
		net: [signin, ping.off],
		access: 'denied',
		steps: [{ wait: 500 }]
	},
	{
		screen: 'signin',
		name: 'signing',
		path: '/signin',
		t: 10,
		net: [signin, ping.up, hold('**/auth/session')],
		steps: [{ wait: 500 }]
	},
	{
		screen: 'signin',
		name: 'signed in',
		path: '/signin',
		t: 10,
		net: [signin, ping.up, session.ok],
		push: push.off,
		steps: [{ wait: 500 }]
	},
	{
		screen: 'signin',
		name: 'signed in, subscribed',
		path: '/signin',
		t: 10,
		net: [signin, ping.up, session.ok],
		push: push.uncommitted,
		steps: [{ wait: 500 }]
	},
	{
		// signed in, then off the tailnet when the server stops taking the session
		screen: 'signin',
		name: 'session expired',
		path: '/signin',
		t: 10,
		net: [signin, ping.up, session.ok],
		steps: [
			{ wait: 500 },
			{ net: ping.off },
			{ net: { url: STREAM, status: 401, body: '' } },
			{ click: '.btn.primary' },
			{ wait: 500 }
		]
	},
	{
		screen: 'signin',
		name: 'grant refused',
		path: '/signin',
		t: 10,
		net: [signin, ping.up, session.refused],
		steps: [{ wait: 500 }]
	},

	// no machine answers, over any screen, once this device has seen the fleet
	{
		screen: 'down',
		name: 'from cache',
		path: '/',
		t: 10,
		steps: [{ wait: 1000 }, { net: down }, { reload: true }, { wait: 5500 }]
	},
	{
		// a first visit, where nothing on the device serves the app
		screen: 'down',
		name: 'from the worker',
		path: '/',
		t: 10,
		net: [offlinePage]
	},
	{
		screen: 'down',
		name: 'nothing kept',
		path: '/',
		t: 10,
		net: [down],
		steps: [{ wait: 500 }]
	},
	{
		screen: 'down',
		name: 'recovering',
		path: '/',
		t: 10,
		steps: [
			{ wait: 1000 },
			{ net: down },
			{ reload: true },
			{ wait: 500 },
			{ restore: API },
			{ wait: 16_000 }
		]
	}
];

const THEMES: Theme[] = ['light', 'dark'];
const VIEWPORTS: Viewport[] = ['phone', 'desktop'];
const MOTIONS: Motion[] = ['full', 'reduced'];

export const slug = (s: string) => s.replace(/[^a-z0-9]+/gi, '-').toLowerCase();

/** every state in every variant */
export function cells(states = STATES): Cell[] {
	return states.flatMap((state) =>
		THEMES.flatMap((theme) =>
			VIEWPORTS.filter((v) => !state.only || state.only === v).flatMap((viewport) =>
				MOTIONS.map((motion) => ({
					id: [state.screen, slug(state.name), theme, viewport, motion].join('.'),
					state,
					theme,
					viewport,
					motion
				}))
			)
		)
	);
}

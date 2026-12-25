<!--
	Notifications on this device: turning them on, the subscription to add to the fleet's list,
	and whether the list has it. It loads only where it shows, on the settings screen and the
	signed-in page, outside every screen's first load.
-->
<script lang="ts">
	import { onDestroy } from 'svelte';
	import { device } from '#lib/auth/device.ts';
	import type { State } from '#lib/derive/job.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { ios, noun, standalone } from '#lib/ui/platform.ts';
	import type { PushView } from '#lib/wire/types.ts';
	import { changed } from './changed.ts';
	import {
		QUIET,
		b64url,
		bytes,
		control,
		endpointHash,
		entry,
		pretty,
		type Browser,
		type Control,
		type Local,
		type Mine,
		type Server
	} from './state.ts';

	/** `name` is the device's name in the session, which names its entry in the list */
	let { name, signin = false }: { name: string; signin?: boolean } = $props();

	const word = noun();
	/** how long the app's worker gets to install before notifications are out of reach */
	const INSTALLS = 10_000;
	/** and the browser to look up its subscription, which it may never do */
	const ANSWERS = 5_000;
	const sleep = (ms: number) => new Promise<null>((done) => setTimeout(done, ms, null));
	const supported = 'PushManager' in window && 'serviceWorker' in navigator;
	const permission = () => ('Notification' in window ? Notification.permission : 'default');

	let browser = $state.raw<Browser>({
		push: supported,
		ios: ios(),
		standalone: standalone(),
		permission: permission()
	});
	let server = $state.raw<Server>({ kind: 'loading' });
	let mine = $state.raw<Mine | null>(null);
	let local = $state.raw<Local>(QUIET);
	/** the subscription has been read, or there is none to read */
	let read = $state(!supported);
	let copied = $state(false);
	let registration = $state.raw<ServiceWorkerRegistration | null>(null);
	/** the served key, decoded while the screen opens so a tap subscribes at once */
	let key: Uint8Array<ArrayBuffer> | null = null;
	let gone = false;

	const c: Control = $derived(
		!read
			? { kind: 'loading' }
			: supported && !registration
				? { kind: 'unready' }
				: control(server, browser, mine, local)
	);
	const edit = $derived(server.kind === 'ok' ? server.push.edit : null);

	async function ask() {
		const path = '/api/push';
		try {
			const res = await fetch(path, {
				headers: await device.headers('GET', path),
				cache: 'no-store',
				signal: AbortSignal.timeout(INSTALLS)
			});
			if (res.status === 404) return void (server = { kind: 'none' });
			if (!res.ok)
				return void (server = { kind: 'failed', why: `the server answered ${res.status}` });
			const push = (await res.json()) as PushView;
			key = bytes(push.key);
			server = { kind: 'ok', push };
		} catch (e) {
			server = { kind: 'failed', why: e instanceof Error ? e.message : String(e) };
		}
	}

	async function look(sub: PushSubscription | null) {
		const e = sub && entry(name, sub.toJSON());
		const k = sub?.options?.applicationServerKey;
		mine = e ? { entry: e, hash: await endpointHash(e.endpoint), key: k ? b64url(k) : null } : null;
	}

	async function start() {
		if (!supported) return;
		registration = await Promise.race([navigator.serviceWorker.ready, sleep(INSTALLS)]);
		if (!registration) return void (read = true);
		await held(registration);
		local = { ...local, changed: await changed.read().catch(() => false) };
		read = true;
	}

	/** looks up the subscription, of which there is none without the permission */
	async function held({ pushManager }: ServiceWorkerRegistration) {
		if (permission() !== 'granted') return look(null);
		const asked = pushManager.getSubscription().catch(() => undefined);
		const sub = await Promise.race([asked, sleep(ANSWERS).then(() => undefined)]);
		local = { ...local, silent: sub === undefined };
		if (sub !== undefined) await look(sub);
	}

	const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

	function subscribe() {
		return registration!.pushManager.subscribe({
			userVisibleOnly: true,
			applicationServerKey: key!
		});
	}

	// Safari lets a page ask only while it handles a tap, so this subscribes before anything else
	function on() {
		if (!registration || !key) return;
		const asked = subscribe();
		local = { ...local, asking: true, failed: null, removed: null };
		asked
			.then(look, (e) => {
				if (permission() !== 'denied') local = { ...local, failed: why(e) };
			})
			.finally(() => {
				local = { ...local, asking: false };
				browser = { ...browser, permission: permission() };
			});
	}

	async function off() {
		const listed = c.kind === 'on' || c.kind === 'stale' || c.kind === 'unknown';
		const sub = await registration?.pushManager.getSubscription();
		try {
			await sub?.unsubscribe();
		} catch (e) {
			return void (local = { ...local, failed: why(e) });
		}
		mine = null;
		local = { ...local, changed: false, removed: listed ? name : null, failed: null };
		changed.clear().catch(() => {});
	}

	let renewing = false;

	/** a subscription made under a key the fleet no longer sends with, made again under its key */
	async function renew() {
		if (renewing) return;
		renewing = true;
		try {
			await (await registration!.pushManager.getSubscription())?.unsubscribe();
			const sub = await subscribe();
			await changed.mark().catch(() => {});
			local = { ...local, changed: true };
			await look(sub);
		} catch (e) {
			mine = null;
			local = { ...local, failed: why(e) };
		} finally {
			renewing = false;
		}
	}

	$effect(() => {
		if (c.kind === 'rotated') renew();
		else if (c.kind === 'on' && local.changed) {
			local = { ...local, changed: false };
			changed.clear().catch(() => {});
		}
	});

	async function copy(text: string) {
		copied = true;
		setTimeout(() => !gone && (copied = false), 1600);
		try {
			await navigator.clipboard.writeText(text);
		} catch {}
	}

	// while away, the person may have changed the permission in Settings, or committed the entry
	// and deployed
	const shown = () => {
		if (document.hidden) return;
		browser = { ...browser, permission: permission() };
		if (server.kind !== 'loading') ask();
		if (registration) held(registration);
	};
	document.addEventListener('visibilitychange', shown);
	onDestroy(() => {
		gone = true;
		document.removeEventListener('visibilitychange', shown);
	});

	ask();
	start();

	const tint = (c: Control): State | null =>
		c.kind === 'on'
			? 'done'
			: c.kind === 'denied' || c.kind === 'stale' || c.kind === 'unknown'
				? 'rolled back'
				: c.kind === 'asking' || c.kind === 'uncommitted'
					? 'waiting'
					: null;

	const says = $derived.by((): [string, string] | null => {
		const { ios } = browser;
		switch (c.kind) {
			case 'off':
				return ['off', 'Get told how each deploy went, and when a machine is in trouble.'];
			case 'asking':
				return ['waiting for you', 'Allow notifications in the prompt.'];
			case 'denied':
				return [
					'blocked',
					ios
						? 'Turn them on in Settings, Notifications, coeus.'
						: 'Allow them for this site in the browser, then come back.'
				];
			case 'install':
				return [
					'only in the Home Screen app',
					'In Safari tap Share, Add to Home Screen, and open coeus from there.'
				];
			case 'unready':
				return ['not ready yet', 'coeus is still installing itself. Open it again in a minute.'];
			case 'silent':
				return ['no answer', `This ${word} does not say. Close coeus and open it again.`];
			case 'unasked':
				return ['out of reach', `The server did not say how to turn them on: ${c.why}.`];
			case 'uncommitted':
				return ['one step left', 'Add this to the subscription list and deploy it.'];
			case 'stale':
				return [
					'changed',
					`This ${word} got a new subscription. Put it in the old one's place in the list and deploy it.`
				];
			case 'on':
				return ['on', `This ${word} hears of deploys and of machines in trouble.`];
			case 'unknown':
				return ['on this side', `Whether the list has this ${word} could not be read: ${c.why}.`];
			default:
				return null;
		}
	});
</script>

{#if c.kind !== 'absent'}
	<section class="push" class:signin aria-busy={server.kind === 'loading'}>
		{#if !signin}<h2>notifications</h2>{/if}
		<div>
			<div class="row">
				<div class="says">
					{#if says}
						<p class="is">
							{#if tint(c)}<Glyph state={tint(c)!} size={16} />{/if}{signin
								? `notifications: ${says[0]}`
								: says[0]}
						</p>
						<p class="sub">{says[1]}</p>
					{:else}
						<p class="sub slow">asking this {word}</p>
					{/if}
				</div>
				{#if c.kind === 'off' || c.kind === 'asking'}
					<button class="btn" disabled={c.kind === 'asking'} onclick={on}>turn on</button>
				{:else if !signin && (c.kind === 'on' || c.kind === 'uncommitted' || c.kind === 'stale' || c.kind === 'unknown')}
					<button class="btn" onclick={off}>turn off</button>
				{/if}
			</div>
			{#if c.kind === 'off' && c.failed}<p class="bad more">{c.failed}</p>{/if}
			{#if c.kind === 'off' && c.removed}
				<p class="sub more">
					The list still has <span class="mono">{c.removed}</span>. Take it out and deploy it.
				</p>
				{#if edit}<p class="mono sub more">{edit}</p>{/if}
			{/if}
			{#if c.kind === 'uncommitted' || c.kind === 'stale'}
				{@const text = pretty(c.entry)}
				<pre>{text}</pre>
				<div class="foot">
					<button class="btn" onclick={() => copy(text)}>{copied ? 'copied' : 'copy'}</button>
					{#if edit}<span class="mono sub">{edit}</span>{/if}
				</div>
			{/if}
		</div>
	</section>
{/if}

<style>
	.row {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 16px;
	}

	.signin {
		display: block;
		padding: 20px 0 0;
		border-top: 1px solid var(--rule);
	}

	.is {
		display: flex;
		align-items: center;
		gap: 8px;
		font-weight: 500;
	}

	.says {
		max-width: 60ch;
	}

	.more {
		margin-top: 8px;
		overflow-wrap: anywhere;
	}

	pre {
		margin-top: 12px;
		padding: 12px 14px;
		border-radius: var(--r1);
		background: var(--bg2);
		font: 400 13px/1.5 var(--m);
		white-space: pre-wrap;
		word-break: break-all;
	}

	.foot {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px 14px;
		margin-top: 10px;
		overflow-wrap: anywhere;
	}
</style>

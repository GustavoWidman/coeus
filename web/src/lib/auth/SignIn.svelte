<!--
	Signing in: the app asks the serving hosts' tailnet addresses every few seconds and signs
	itself in through the first that answers, then says until when the session lasts.
-->
<script lang="ts">
	import { onDestroy } from 'svelte';
	import { day } from '#lib/derive/format.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { go } from '#lib/nav/router.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import { noun, standalone } from '#lib/ui/platform.ts';
	import { device as stored } from './device.ts';
	import { PROBING, access, hosts, name, next, ping, signIn, step, type Phase } from './signin.ts';

	const word = noun();
	const app = standalone();

	let phase = $state.raw<Phase>(PROBING);
	/** a session this device held, which the server no longer takes */
	let expired = $state(false);
	let list: string[] | null = null;
	let addr = $state<string | null>(null);
	let copied = $state(false);
	/** the browser will ask the person before it lets the page reach the tailnet */
	let asks = $state(false);
	/** the newest round; one that a later one overtook changes nothing */
	let turn = 0;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let gone = false;

	stored.session().then((s) => (expired = !!s && (!!s.ended || s.viewer.expires_at <= Date.now())));

	async function round() {
		clearTimeout(timer);
		if (gone || document.hidden) return;
		const mine = ++turn;
		try {
			list ??= await hosts();
			addr = list[0] ?? null;
			const via = await ping(list);
			const barred = !via && (await access())?.state === 'denied';
			if (mine !== turn) return;
			if (!via) phase = step(phase, { kind: barred ? 'barred' : 'unanswered' }, Date.now());
			else {
				phase = step(phase, { kind: 'answered', via }, Date.now());
				phase = step(phase, await signIn(via), Date.now());
			}
		} catch {
			if (mine !== turn) return;
			phase = step(phase, { kind: 'failed', why: 'no coeus host answered' }, Date.now());
		}
		const at = next(phase, Date.now());
		if (at !== null && !gone) timer = setTimeout(round, Math.max(0, at - Date.now()));
	}

	const again = () => {
		phase = PROBING;
		round();
	};
	/** asks at once, if it is still asking */
	const sooner = () => {
		if (next(phase, Date.now()) !== null) round();
	};
	const shown = () => {
		if (!document.hidden) sooner();
	};
	access().then((status) => {
		if (!status || gone) return;
		const read = () => (asks = status.state === 'prompt');
		status.onchange = () => {
			read();
			sooner();
		};
		read();
	});
	document.addEventListener('visibilitychange', shown);
	onDestroy(() => {
		gone = true;
		clearTimeout(timer);
		document.removeEventListener('visibilitychange', shown);
	});
	round();

	let timed: ReturnType<typeof setTimeout> | undefined;
	async function copy() {
		if (!addr) return;
		try {
			await navigator.clipboard.writeText(addr);
		} catch {
			return;
		}
		copied = true;
		clearTimeout(timed);
		timed = setTimeout(() => (copied = false), 1600);
	}

	const says = $derived.by((): { title: string; text: string } => {
		if (phase.kind === 'refused')
			return {
				title: 'This device may not sign in',
				text: `${name(phase.via)} answered, but the tailnet's policy gives this ${word} no access to coeus. Once it does, try again.`
			};
		if (phase.kind === 'barred')
			return {
				title: 'Let coeus reach your tailnet',
				text: `This browser keeps coeus off your local network, and it counts the tailnet as part of it. Allow local network access for this site and coeus signs in by itself.`
			};
		return expired
			? {
					title: 'Your session ended',
					text: `It lasts 7 days from the last time this ${word} was on the tailnet. Turn on Tailscale and coeus signs in by itself.`
				}
			: {
					title: 'Sign in on your tailnet',
					text: `Turn on Tailscale on this ${word} and coeus signs in by itself. After that it opens from anywhere for 7 days.`
				};
	});
	const doing = $derived(
		phase.kind === 'signing'
			? `signing in through ${name(phase.via)}`
			: phase.kind === 'refused'
				? `refused: ${phase.why}`
				: phase.kind === 'barred'
					? 'local network access is blocked'
					: phase.kind === 'probing' && phase.checked !== null
						? (phase.failure ?? 'not on the tailnet yet, still looking')
						: 'looking for the tailnet'
	);
</script>

<svelte:head><title>sign in, coeus</title></svelte:head>

<main id="main" tabindex="-1">
	<div class="card">
		<p class="brand">
			<Glyph
				state={phase.kind === 'signed_in'
					? 'done'
					: phase.kind === 'refused'
						? 'failed'
						: 'waiting'}
				size={22}
			/>coeus
		</p>
		{#if phase.kind === 'signed_in'}
			{@const { viewer, via } = phase.session}
			<h1>Signed in</h1>
			<p class="sub">
				This {word} opens coeus from anywhere until {day(viewer.expires_at, now.ms)}. Opening it on
				the tailnet starts that over.
			</p>
			<dl class="facts">
				<div>
					<dt>account</dt>
					<dd>{viewer.login}</dd>
				</div>
				<div>
					<dt>device</dt>
					<dd>{viewer.device}, {app ? 'Home Screen app' : 'browser'}</dd>
				</div>
				<div>
					<dt>through</dt>
					<dd>{name(via)}</dd>
				</div>
			</dl>
			<button class="btn primary" onclick={() => go({ screen: 'fleet' }, { replace: true })}>
				open the fleet
			</button>
			{#await import('#lib/push/Notifications.svelte') then m}
				<m.default name={viewer.device} signin />
			{/await}
		{:else}
			<h1>{says.title}</h1>
			<p class="sub">{says.text}</p>
			<p class="doing" role="status">{doing}</p>
			{#if phase.kind === 'refused'}
				<button class="btn primary" onclick={again}>try again</button>
			{:else if addr && phase.kind !== 'barred'}
				<div class="addr">
					<code>{addr.replace(/^https:\/\//, '')}</code>
					<button class="btn" onclick={copy}>{copied ? 'copied' : 'copy'}</button>
				</div>
				<p class="sub small">
					It asks this address, which answers only on the tailnet.
					{#if asks}If the browser asks about your local network, allow it.{/if}
				</p>
			{/if}
		{/if}
	</div>
</main>

<style>
	main {
		display: grid;
		place-items: center;
		min-height: 100dvh;
		padding: calc(24px + env(safe-area-inset-top)) var(--pad)
			calc(24px + env(safe-area-inset-bottom));
	}

	.card {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 14px;
		width: 100%;
		max-width: 440px;
	}

	.brand {
		display: flex;
		align-items: center;
		gap: 9px;
		margin-bottom: 18px;
		font-size: var(--s4);
		font-weight: 600;
		letter-spacing: -0.02em;
	}

	.doing {
		padding: 10px 0 2px;
		font-weight: 500;
	}

	.addr {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 5px 5px 5px 14px;
		border-radius: var(--r2);
		box-shadow: inset 0 0 0 1px var(--rule2);
	}

	code {
		flex: 1;
		min-width: 0;
		overflow-wrap: anywhere;
	}

	.small {
		font-size: 14px;
	}

	.btn {
		min-height: 46px;
	}

	.addr .btn {
		min-height: 38px;
	}
</style>

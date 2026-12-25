<!-- This device: who it is to the fleet, how the app looks on it, and what it is told. -->
<script lang="ts">
	import Seg from '#lib/control/Seg.svelte';
	import { orders } from '#lib/control/orders.svelte.ts';
	import { device } from '#lib/auth/device.ts';
	import { day } from '#lib/derive/format.ts';
	import Screen from '#lib/shell/Screen.svelte';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import { appearance } from '#lib/ui/theme.svelte.ts';
	import { noun, standalone } from '#lib/ui/platform.ts';

	const word = noun();
	const app = standalone();
	const viewer = $derived(fleet.viewer);

	let via = $state<string | null>(null);
	device.session().then((s) => {
		if (s?.via) via = new URL(s.via).hostname.split('.')[0];
	});
</script>

<Screen title="settings" narrow>
	<h1 class="desk">settings</h1>
	<section>
		<h2>this {word}</h2>
		{#if viewer}
			<dl class="facts">
				<div>
					<dt>device</dt>
					<dd>{viewer.device}, {app ? 'Home Screen app' : 'browser'}</dd>
				</div>
				<div>
					<dt>account</dt>
					<dd>{viewer.login}</dd>
				</div>
				<div>
					<dt>signed in</dt>
					<dd>
						until {day(viewer.expires_at, now.ms)}{via ? `, by ${via}` : ''}
						<span class="sub">Opening coeus on the tailnet renews it.</span>
					</dd>
				</div>
			</dl>
		{/if}
	</section>

	<section>
		<h2>appearance</h2>
		<div class="seg">
			<Seg
				label="appearance"
				options={[
					{ value: 'system', name: 'system' },
					{ value: 'light', name: 'light' },
					{ value: 'dark', name: 'dark' }
				]}
				bind:value={appearance.theme}
			/>
		</div>
	</section>

	{#if viewer}
		{#await import('#lib/push/Notifications.svelte') then m}<m.default
				name={viewer.device}
			/>{/await}
	{/if}

	<section>
		<h2>orders</h2>
		<p>
			{#if !orders.known}
				<span class="sub slow">asking the server</span>
			{:else if orders.on}
				Deploys, rollbacks and reboots are sent over the tailnet, signed by this {word}.
			{:else}
				This fleet takes none from the app. Set <code>services.coeus.web.control.enable</code> on a serving
				machine to change that.
			{/if}
		</p>
	</section>

	<section>
		<h2>coeus</h2>
		<dl class="facts">
			<div>
				<dt>served by</dt>
				<dd>{fleet.servedBy}</dd>
			</div>
			{#if fleet.build}<div>
					<dt>build</dt>
					<dd class="mono">{fleet.build}</dd>
				</div>{/if}
		</dl>
	</section>
</Screen>

<style>
	h1 {
		margin-bottom: 8px;
	}

	section,
	:global(.push) {
		display: grid;
		grid-template-columns: 220px minmax(0, 1fr);
		gap: 8px 32px;
		padding: 22px 0;
		border-top: 1px solid var(--rule);
	}

	p {
		max-width: 60ch;
	}

	dd .sub {
		display: block;
	}

	.seg {
		justify-self: start;
	}

	.facts > :first-child {
		padding-top: 0;
	}

	@media (max-width: 820px) {
		section,
		:global(.push) {
			grid-template-columns: minmax(0, 1fr);
			gap: 10px;
			padding: 14px 0 22px;
			border: 0;
		}

		.seg {
			justify-self: stretch;
		}

		.facts > :first-child {
			padding-top: 10px;
		}
	}
</style>

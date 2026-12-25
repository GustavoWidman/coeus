<!-- Beside every screen on a wide window: where to go, and how each machine is. -->
<script lang="ts">
	import { status } from '#lib/derive/machine.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { nav } from '#lib/nav/router.svelte.ts';
	import { href, tab } from '#lib/nav/routes.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import Stale from './Stale.svelte';

	let { find }: { find: () => void } = $props();

	const route = $derived(nav.route);
	const host = $derived('host' in route ? route.host : null);
	const at = $derived(tab(route));
	const mac = /Mac|iP/.test(navigator.platform);
	const current = (is: boolean) => (is ? 'page' : undefined);
</script>

<nav class="side" aria-label="coeus">
	<a class="brand" href="/"><Glyph state="done" size={19} />coeus</a>
	<button class="find" onclick={find}>
		<Icon name="search" size={16} /><span>find or do</span><kbd>{mac ? '⌘K' : 'ctrl K'}</kbd>
	</button>
	<ul>
		<li>
			<a
				href="/"
				class:here={at === 'fleet' && !host}
				aria-current={current(route.screen === 'fleet')}
			>
				fleet
			</a>
		</li>
		<li>
			<a
				href="/deployments"
				class:here={at === 'deployments'}
				aria-current={current(route.screen === 'deployments')}
			>
				deployments
			</a>
		</li>
	</ul>
	{#if fleet.ready}
		<h2>machines</h2>
		<ul>
			{#each fleet.machines as card (card.host)}
				{@const s = status(card, fleet.progress[card.host], now.ms)}
				<li>
					<a
						href={href({ screen: 'machine', host: card.host })}
						class:here={host === card.host}
						aria-current={current(route.screen === 'machine' && host === card.host)}
					>
						<Glyph state={s.state} share={s.share} />
						<span class="name">{card.host}</span>
						<span class="word" class:run={s.state === 'running'}>{s.word}</span>
					</a>
				</li>
			{/each}
		</ul>
	{/if}
	<div class="foot">
		<Stale />
		<a href="/settings" class:here={at === 'settings'} aria-current={current(at === 'settings')}>
			<span class="name">settings</span>
			{#if fleet.viewer}<span class="word">{fleet.viewer.login.split('@')[0]}</span>{/if}
		</a>
	</div>
</nav>

<style>
	.side {
		position: fixed;
		inset: 0 auto 0 0;
		width: 248px;
		display: flex;
		flex-direction: column;
		padding: 18px 12px 14px;
		overflow-y: auto;
		border-right: 1px solid var(--rule);
	}

	.brand {
		display: flex;
		align-items: center;
		gap: 9px;
		padding: 6px 10px;
		font-size: var(--s4);
		font-weight: 600;
		letter-spacing: -0.02em;
	}

	.find {
		display: flex;
		align-items: center;
		gap: 8px;
		min-height: 34px;
		margin: 14px 0;
		padding: 0 8px 0 10px;
		border-radius: var(--r1);
		box-shadow: inset 0 0 0 1px var(--rule2);
		color: var(--mute);
	}

	.find span,
	.name {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	h2 {
		padding: 20px 10px 6px;
		font-size: 13px;
		font-weight: 400;
		letter-spacing: 0;
		color: var(--mute);
	}

	li a,
	.foot a {
		display: flex;
		align-items: center;
		gap: 10px;
		min-height: 34px;
		padding: 0 10px;
		border-radius: var(--r1);
		color: var(--ink2);
		font-weight: 500;
	}

	.here {
		background: var(--bg2);
		color: var(--ink) !important;
	}

	.word {
		color: var(--mute);
		font-weight: 400;
	}

	.word.run {
		color: var(--acc-t);
	}

	.foot {
		display: grid;
		gap: 10px;
		margin-top: auto;
		padding-top: 16px;
	}

	@media (hover: hover) {
		li a:not(.here):hover,
		.foot a:not(.here):hover,
		.find:hover {
			background: var(--press);
		}
	}
</style>

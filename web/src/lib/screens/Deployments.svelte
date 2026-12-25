<!-- Every deployment, newest first, by day. -->
<script lang="ts">
	import { untrack } from 'svelte';
	import { sheet } from '#lib/control/sheet.svelte.ts';
	import { orders } from '#lib/control/orders.svelte.ts';
	import Seg from '#lib/control/Seg.svelte';
	import { older } from '#lib/data/past.ts';
	import { standing } from '#lib/derive/deployment.ts';
	import { day } from '#lib/derive/format.ts';
	import { changes } from '#lib/derive/source.ts';
	import OrderRow from '#lib/parts/OrderRow.svelte';
	import Screen from '#lib/shell/Screen.svelte';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import Pick from '#lib/ui/Pick.svelte';
	import type { DeploymentView } from '#lib/wire/types.ts';

	const kinds = [
		{ value: 'all', name: 'all' },
		{ value: 'deploys', name: 'deploys' },
		{ value: 'previews', name: 'previews' }
	] as const;
	const results = [
		{ value: 'any', name: 'any' },
		{ value: 'running', name: 'running' },
		{ value: 'done', name: 'done' },
		{ value: 'failed', name: 'failed' },
		{ value: 'rolled back', name: 'rolled back' },
		{ value: 'cancelled', name: 'cancelled' }
	] as const;

	let kind = $state<(typeof kinds)[number]['value']>('all');
	let result = $state<(typeof results)[number]['value']>('any');

	const all = $derived.by(() => {
		const known = new Set(fleet.deployments.map((d) => d.order));
		return [...fleet.deployments, ...older.items.filter((d) => !known.has(d.order))];
	});
	const newest = $derived(fleet.deployments[0]?.order);
	$effect(() => {
		if (newest) untrack(() => void older.meet(fleet.deployments));
	});
	const fits = (d: DeploymentView) =>
		(kind === 'all' || (kind === 'deploys') === changes(d.action)) &&
		(result === 'any' || standing(d, fleet.look, now.ms).state === result);

	const days = $derived.by(() => {
		const out: { name: string; list: DeploymentView[] }[] = [];
		for (const d of all.filter(fits)) {
			const name = day(d.ordered_at, now.ms);
			if (out.at(-1)?.name !== name) out.push({ name, list: [] });
			out.at(-1)!.list.push(d);
		}
		return out;
	});

	/** asks for the page after the last as its end comes near */
	const near = (el: HTMLElement) => {
		const seen = new IntersectionObserver((e) => e.some((x) => x.isIntersecting) && older.next(), {
			rootMargin: '600px'
		});
		seen.observe(el);
		return () => seen.disconnect();
	};
</script>

{#snippet offer()}
	{#if orders.on}<button class="btn" onclick={() => sheet.open()}>deploy</button>{/if}
{/snippet}

<Screen title="deployments" action={offer}>
	<header>
		<h1 class="desk">deployments</h1>
		<div class="filters">
			<Seg label="which" options={kinds} bind:value={kind} />
			<Pick label="result" value={result} options={results} change={(v) => (result = v)} />
			<span class="desk">{@render offer()}</span>
		</div>
	</header>
	{#each days as { name, list } (name)}
		<section>
			<h2>{name}</h2>
			<ul>
				{#each list as d (d.order)}<li><OrderRow {d} long /></li>{/each}
			</ul>
		</section>
	{/each}
	<!-- a new page brings the end of the list back into view, or this asks again -->
	{#key older.items.length}
		{#if older.more && !older.problem}<div {@attach near}></div>{/if}
	{/key}
	{#if older.problem}
		<p class="end">
			The older ones did not come: {older.problem}.
			<button class="in" onclick={() => older.next()}>try again</button>
		</p>
	{:else if older.loading}
		<p class="end slow">reading older deployments</p>
	{:else if !days.length}
		<p class="end">
			No {result === 'any' ? '' : result === 'done' ? 'successful ' : `${result} `}{kind === 'all'
				? 'deployments'
				: kind}.
		</p>
	{/if}
</Screen>

<style>
	header {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 16px;
	}

	.filters {
		display: flex;
		flex-wrap: wrap;
		gap: 10px;
	}

	section {
		padding-top: 28px;
	}

	h2 {
		margin-bottom: 8px;
	}

	li {
		border-top: 1px solid var(--rule);
	}

	.end {
		padding: 24px 0;
		color: var(--mute);
	}

	@media (max-width: 820px) {
		.filters {
			width: 100%;
			padding-top: 4px;
		}

		.filters > :global(.seg) {
			width: 100%;
		}

		.filters > :global(.pick) {
			flex: 1;
		}
	}
</style>

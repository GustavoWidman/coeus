<!--
	What a deployment changes in the packages of its machines, the largest changes first, the
	part of a version that changed set apart from the part that did not.
-->
<script lang="ts">
	import { delta, names, plural } from '#lib/derive/format.ts';
	import { versions } from '#lib/derive/version.ts';
	import type { FleetChangeView, PackageChangeView } from '#lib/wire/types.ts';

	let {
		changes,
		first = 12
	}: {
		changes: readonly (PackageChangeView | FleetChangeView)[];
		/** how many show before asking for the rest */
		first?: number;
	} = $props();

	let all = $state(false);

	const sorted = $derived(
		[...changes].sort((a, b) => Math.abs(b.size_delta) - Math.abs(a.size_delta))
	);
	const shown = $derived(all ? sorted : sorted.slice(0, first));
	const several = $derived(changes.some((c) => 'hosts' in c));

	const sum = $derived.by(() => {
		const added = changes.filter((c) => !c.before.length).length;
		const removed = changes.filter((c) => !c.after.length).length;
		const changed = changes.length - added - removed;
		const parts = [
			changed && `${changed} changed`,
			added && `${added} new`,
			removed && `${removed} removed`,
			delta(changes.reduce((x, c) => x + c.size_delta, 0))
		];
		return parts.filter(Boolean).join(', ');
	});
</script>

<section class="block">
	<h2>packages</h2>
	<p class="sub">{sum}.</p>
	<ul>
		{#each shown as c, i (i)}
			{@const v = versions(c.before, c.after)}
			<li class:several>
				<code>{c.name}</code>
				<span class="mono v">
					{#if !c.before.length}
						<span>new</span> <b>{c.after.join(', ')}</b>
					{:else if !c.after.length}
						<span>removed</span> {c.before.join(', ')}
					{:else}
						{v.same}<s>{v.from}</s> → {v.same}<b>{v.to}</b>
					{/if}
				</span>
				{#if 'hosts' in c}<span class="hosts">{names(c.hosts)}</span>{/if}
				<span class="size">{delta(c.size_delta)}</span>
			</li>
		{/each}
	</ul>
	{#if !all && sorted.length > first}
		<button class="more" onclick={() => (all = true)}>
			show all {plural(sorted.length, 'package')}
		</button>
	{/if}
</section>

<style>
	ul {
		margin-top: 10px;
	}

	li {
		display: grid;
		gap: 2px 16px;
		align-items: baseline;
		padding: 9px 0;
		border-top: 1px solid var(--rule);
	}

	code {
		min-width: 0;
		overflow-wrap: anywhere;
	}

	.v,
	.hosts {
		color: var(--mute);
		overflow-wrap: anywhere;
	}

	.v b {
		font-weight: 500;
		color: var(--ink);
	}

	.v s {
		text-decoration: none;
		color: var(--ink2);
	}

	.size {
		text-align: right;
		white-space: nowrap;
	}

	.more {
		padding: 12px 0;
		font-weight: 500;
		text-decoration: underline;
		text-decoration-color: var(--rule2);
		text-underline-offset: 4px;
	}

	@media (min-width: 821px) {
		li {
			grid-template-columns: minmax(0, 1.2fr) minmax(0, 1.4fr) 84px;
		}

		.several {
			grid-template-columns: minmax(0, 1.2fr) minmax(0, 1.2fr) minmax(0, 1fr) 84px;
		}
	}

	@media (max-width: 820px) {
		li {
			grid-template-columns: minmax(0, 1fr) auto;
			padding: 11px 0;
		}

		.size {
			grid-area: 1 / 2;
		}

		.v {
			grid-area: 2 / 1 / auto / 3;
		}

		.hosts {
			grid-area: 3 / 1 / auto / 3;
			font-size: 15px;
		}
	}
</style>

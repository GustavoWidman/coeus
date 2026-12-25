<!-- What a wide window reads the log with: search, one build's lines, everything nix said. -->
<script lang="ts">
	import { plural } from '#lib/derive/format.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import { toast } from '#lib/shell/toasts.svelte.ts';
	import Search from './Search.svelte';
	import type { View } from './view.svelte.ts';

	let { view }: { view: View } = $props();

	let search: Search;
	const errors = $derived((void view.version, view.listing.errors.length));
	const count = $derived((void view.version, view.listing.shown.length));

	async function copy() {
		try {
			await view.copy();
			toast('done', `${plural(count, 'line')} copied`);
		} catch {
			toast('failed', 'The browser did not let coeus copy.');
		}
	}

	function keys(e: KeyboardEvent) {
		if (e.metaKey || e.ctrlKey || e.altKey) return;
		if (e.target instanceof Element && e.target.closest('input, select, dialog, [role=slider]'))
			return;
		if (e.key === '/') search.focus();
		else if (e.key === 'e') view.error();
		else if (e.key === 'End' || e.key === 'G') void view.follow();
		else return;
		e.preventDefault();
	}
</script>

<svelte:window onkeydown={keys} />

<div class="tools" role="toolbar" aria-label="log">
	<Search bind:this={search} {view} />
	{#if view.show.from}
		<button class="btn from" onclick={() => view.set({ from: null })} title="show every line">
			<span class="mono">{view.show.from}</span><Icon name="close" size={15} />
		</button>
	{/if}
	{#if errors}
		<button class="btn" onclick={() => view.error()} title="next error (e)">
			{plural(errors, 'error')}<Icon name="down" size={16} />
		</button>
	{/if}
	<button
		class="btn"
		class:on={view.show.details}
		aria-pressed={view.show.details}
		onclick={() => view.set({ details: !view.show.details })}
		title="also what nix copies and repeats"
	>
		details
	</button>
	<button class="btn" onclick={copy}>copy</button>
	<button
		class="btn"
		class:on={view.pinned}
		aria-pressed={view.pinned}
		onclick={() => view.follow()}
		title={view.job.over ? 'to the end (End)' : 'stay at the end as lines come (End)'}
	>
		{view.job.over ? 'to the end' : 'follow'}
	</button>
</div>

<style>
	.tools {
		display: flex;
		gap: 8px;
	}

	.from {
		max-width: 260px;
	}

	.from span {
		overflow: hidden;
		text-overflow: ellipsis;
	}

	.on {
		background: var(--bg2);
		box-shadow: inset 0 0 0 1px var(--ink);
	}
</style>

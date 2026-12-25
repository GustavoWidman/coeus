<!-- Finds something in the log, and steps from one match to the next. -->
<script lang="ts">
	import Icon from '#lib/ui/Icon.svelte';
	import type { View } from './view.svelte.ts';

	let { view, close }: { view: View; close?: () => void } = $props();

	let input: HTMLInputElement;
	export const focus = () => (input.focus({ preventScroll: true }), input.select());

	const hits = $derived((void view.version, view.listing.hits.length));

	function keys(e: KeyboardEvent) {
		if (e.key === 'Enter') {
			e.preventDefault();
			view.step(e.shiftKey ? -1 : 1);
		} else if (e.key === 'Escape') {
			e.preventDefault();
			e.stopPropagation();
			if (view.show.query) view.search('');
			else if (close) close();
			else input.blur();
		}
	}
</script>

<div class="find">
	<Icon name="search" size={18} />
	<input
		bind:this={input}
		type="search"
		value={view.show.query}
		oninput={(e) => view.search(e.currentTarget.value)}
		onkeydown={keys}
		placeholder="search the log"
		aria-label="search the log"
		autocomplete="off"
		autocapitalize="off"
		spellcheck="false"
		enterkeyhint="search"
	/>
	<span class="count" aria-live="polite">
		{#if view.show.query}
			{hits ? `${view.hit + 1} of ${hits}` : 'none'}
		{:else if !close}
			<kbd>/</kbd>
		{/if}
	</span>
	{#if view.show.query || close}
		<button class="ib" disabled={!hits} onclick={() => view.step(-1)} aria-label="previous match">
			<Icon name="up" size={18} />
		</button>
		<button class="ib" disabled={!hits} onclick={() => view.step(1)} aria-label="next match">
			<Icon name="down" size={18} />
		</button>
	{/if}
	{#if close}
		<button class="ib" onclick={close} aria-label="close the search">
			<Icon name="close" size={18} />
		</button>
	{/if}
</div>

<style>
	.find {
		display: flex;
		align-items: center;
		flex: 1;
		min-width: 0;
		padding-left: 10px;
		border-radius: var(--r1);
		box-shadow: inset 0 0 0 1px var(--rule2);
		color: var(--mute);
	}

	.find:focus-within {
		box-shadow: inset 0 0 0 2px var(--acc);
	}

	input {
		flex: 1;
		min-width: 0;
		height: var(--ctl);
		padding: 0 8px;
		color: var(--ink);
		outline: none;
		appearance: none;
	}

	input::-webkit-search-cancel-button {
		display: none;
	}

	input::placeholder {
		color: var(--mute);
		opacity: 1;
	}

	.count {
		min-width: 44px;
		padding-right: 6px;
		text-align: right;
		white-space: nowrap;
	}

	.ib {
		color: var(--ink);
	}

	@media (max-width: 820px) {
		input {
			/* iOS zooms into a field set smaller than this */
			font-size: 16px;
		}

		.ib {
			width: 40px;
		}
	}
</style>

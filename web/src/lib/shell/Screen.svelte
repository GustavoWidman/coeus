<!--
	What every screen stands in. On a phone it has a bar on top, with the way back and what the
	screen is once its own title has scrolled away; the bar is opaque and part of the page, so
	the system draws nothing over it.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { back, nav } from '#lib/nav/router.svelte.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import { width } from '#lib/ui/width.svelte.ts';
	import Stale from './Stale.svelte';

	let {
		title,
		narrow = false,
		dock = false,
		action,
		bar,
		children
	}: {
		title: string;
		/** nothing on it needs more than a column to read */
		narrow?: boolean;
		/** it has a bar of its own at the bottom, in place of the tabs */
		dock?: boolean;
		/** what a phone offers in the bar of a screen without a way back */
		action?: Snippet;
		/** takes the bar's place */
		bar?: Snippet;
		children: Snippet;
	} = $props();

	let scrolled = $state(false);
	$effect(() => {
		const look = () => (scrolled = scrollY > 44);
		look();
		addEventListener('scroll', look, { passive: true });
		return () => removeEventListener('scroll', look);
	});
</script>

<svelte:head><title>{title === 'fleet' ? 'coeus' : `${title}, coeus`}</title></svelte:head>

{#if width.phone}
	<header class="bar" class:scrolled class:root={!nav.back}>
		{#if bar}
			{@render bar()}
		{:else if nav.back}
			<button class="back" onclick={back}><Icon name="back" size={24} />{nav.back}</button>
			<span class="title" aria-hidden="true">{title}</span>
		{:else}
			<h1>{title}</h1>
			{@render action?.()}
		{/if}
	</header>
{/if}
<main id="main" tabindex="-1" class:narrow class:dock class:old={fleet.link === 'down'}>
	{#if width.phone}<Stale />{/if}
	{@render children()}
</main>

<style>
	main {
		max-width: 1260px;
		margin: 0 auto;
		padding: 30px var(--pad) 72px;
	}

	.narrow > :global(*) {
		max-width: 1000px;
	}

	@media (max-width: 820px) {
		main {
			padding: 0 var(--pad) calc(var(--tabs) + 32px);
		}

		.dock {
			padding-bottom: 0;
		}

		.bar {
			position: sticky;
			top: 0;
			z-index: 4;
			display: flex;
			align-items: center;
			gap: 12px;
			min-height: 52px;
			padding: 0 var(--pad);
			background: var(--bg);
			view-transition-name: bar;
		}

		/* an app added to the Home Screen when it still drew under the status bar has the system
		   blur whatever is there: its bar starts below the blur, over plain background */
		@supports (padding: env(safe-area-inset-top)) {
			.bar {
				padding-top: calc(env(safe-area-inset-top) * 1.45);
			}
		}

		.bar::after {
			content: '';
			position: absolute;
			inset: auto 0 0;
			height: 1px;
			background: var(--rule);
			opacity: 0;
		}

		.scrolled::after {
			opacity: 1;
		}

		.root {
			min-height: 60px;
		}

		h1 {
			flex: 1;
			font-size: 30px;
		}

		.back {
			display: flex;
			align-items: center;
			flex: none;
			min-height: 48px;
			max-width: 52%;
			margin-left: -8px;
			padding-right: 12px;
			font-weight: 500;
			white-space: nowrap;
		}

		.back:active {
			opacity: 0.5;
		}

		.title {
			flex: 1;
			min-width: 0;
			text-align: right;
			font-weight: 600;
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
			opacity: 0;
			transition: opacity var(--t2) var(--e);
		}

		.scrolled .title {
			opacity: 1;
		}
	}
</style>

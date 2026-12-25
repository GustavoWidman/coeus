<!-- What the middle of a large dial reads: a word over it, one big figure, two lines under it. -->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { State } from '#lib/derive/job.ts';

	let {
		over,
		figure,
		word = false,
		line,
		tint,
		under,
		href,
		extra
	}: {
		over?: string;
		figure: string;
		/** the figure is a word, set smaller */
		word?: boolean;
		line?: string;
		tint?: State;
		under?: string;
		href?: string;
		extra?: Snippet;
	} = $props();
</script>

<svelte:element this={href ? 'a' : 'div'} class="read" {href}>
	{#if over}<span class="dim">{over}</span>{/if}
	<b class:word>{figure}</b>
	{#if line}<span class="line {tint}">{line}</span>{/if}
	{#if under}<span class="dim">{under}</span>{/if}
	{@render extra?.()}
</svelte:element>

<style>
	.read {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 2px;
		max-width: 60%;
	}

	b {
		font-size: 60px;
		font-weight: 600;
		line-height: 1.04;
		letter-spacing: -0.035em;
	}

	.word {
		font-size: 38px;
		letter-spacing: -0.03em;
		line-height: 1.15;
	}

	.line {
		font-size: var(--s4);
		font-weight: 500;
		line-height: 1.3;
		text-wrap: balance;
		overflow-wrap: anywhere;
	}

	.running {
		color: var(--acc-t);
	}

	.failed {
		color: var(--bad-t);
	}

	.dim {
		font-size: var(--s3);
		color: var(--mute);
	}

	@container dial (min-width: 690px) {
		.read {
			max-width: 56%;
		}

		b {
			font-size: 84px;
		}

		.word {
			font-size: 52px;
		}

		.line {
			font-size: 19px;
		}

		.dim {
			font-size: 16px;
		}
	}
</style>

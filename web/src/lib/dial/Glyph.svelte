<!--
	The dial at the size of a word: a ring, and a centre that says which state it is, so each one
	reads without its colour.
-->
<script lang="ts">
	import type { State } from '#lib/derive/job.ts';

	let { state, share = 0, size }: { state: State; share?: number; size?: number } = $props();

	const R = 7.6;
	const at = (turn: number) => {
		const a = (turn * 360 - 90) * (Math.PI / 180);
		return `${(10 + R * Math.cos(a)).toFixed(2)} ${(10 + R * Math.sin(a)).toFixed(2)}`;
	};
	const arc = (from: number, to: number) =>
		`M${at(from)}A${R} ${R} 0 ${to - from > 0.5 ? 1 : 0} 1 ${at(to)}`;
	// steps of a hundredth, so the ring is drawn again only when it looks different
	const done = $derived(Math.round(Math.min(0.99, Math.max(0.04, share)) * 100) / 100);
</script>

<svg
	class="glyph"
	class:run={state === 'running'}
	class:bad={state === 'failed'}
	class:warn={state === 'rolled back'}
	class:mute={['asleep', 'waiting', 'cancelled', 'interrupted', 'superseded'].includes(state)}
	viewBox="0 0 20 20"
	style:--size={size ? `${size}px` : null}
	aria-hidden="true"
>
	{#if state === 'running'}
		<circle class="off" cx="10" cy="10" r={R} />
		<path d={arc(0, done)} />
		<circle class="dot" cx="10" cy="10" r="2.9" />
	{:else if state === 'behind'}
		<path d={arc(0.25, 1)} />
		<circle class="dot" cx="10" cy="10" r="2.9" />
	{:else if state === 'rolled back'}
		<path d={arc(0.02, 0.75)} /><path d="M10.6 5.4V2.3H7.2" />
	{:else if state === 'waiting' || state === 'superseded'}
		<circle cx="10" cy="10" r={R} stroke-dasharray="2 2.775" />
	{:else if state === 'frozen'}
		<circle cx="10" cy="10" r={R} />
		<path class="thin" d="M10 6v8M6.5 8l7 4m0-4l-7 4" />
	{:else if state === 'asleep'}
		<circle class="thin" cx="10" cy="10" r={R} /><path class="thin" d="M7 10h6" />
	{:else}
		<circle cx="10" cy="10" r={R} />
		{#if state === 'failed'}
			<path d="M7.4 7.4l5.2 5.2m0-5.2l-5.2 5.2" />
		{:else if state === 'cancelled' || state === 'interrupted'}
			<path d="M6.6 13.4l6.8-6.8" />
		{:else if state === 'unreachable'}
			<path d="M10 6.4v4.2m0 2.6v.2" />
		{:else}
			<circle class="dot" cx="10" cy="10" r="2.9" />
		{/if}
	{/if}
</svg>

<style>
	.glyph {
		width: var(--size, 18px);
		height: var(--size, 18px);
		flex: none;
		fill: none;
		stroke: currentColor;
		stroke-width: 2.2;
	}

	.run {
		color: var(--acc);
	}

	.bad {
		color: var(--bad);
	}

	.warn {
		color: var(--warn);
	}

	.mute {
		color: var(--mute);
	}

	.dot {
		fill: currentColor;
		stroke: none;
	}

	.off {
		stroke: var(--off);
	}

	.thin {
		stroke-width: 1.4;
	}

	@media (max-width: 820px) {
		.glyph {
			width: var(--size, 20px);
			height: var(--size, 20px);
		}
	}
</style>

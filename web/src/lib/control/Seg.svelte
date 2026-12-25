<!-- One of a few, the chosen one under a cover that slides to it. -->
<script lang="ts" generics="T extends string">
	let {
		label,
		options,
		value = $bindable()
	}: { label: string; options: readonly { value: T; name: string }[]; value: T } = $props();

	const id = $props.id();
	const at = $derived(options.findIndex((o) => o.value === value));
	const side = $derived(100 / options.length);

	function keys(e: KeyboardEvent) {
		const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
		if (!by) return;
		e.preventDefault();
		const next = options[(at + by + options.length) % options.length];
		value = next.value;
		document.getElementById(`${id}-${next.value}`)?.focus();
	}
</script>

<div class="seg" role="radiogroup" aria-label={label} style:--n={options.length}>
	{#each options as o (o.value)}
		<button
			id="{id}-{o.value}"
			role="radio"
			aria-checked={o.value === value}
			tabindex={o.value === value ? 0 : -1}
			onclick={() => (value = o.value)}
			onkeydown={keys}
		>
			{o.name}
		</button>
	{/each}
	<div
		class="on"
		aria-hidden="true"
		style:clip-path="inset(0 {100 - (at + 1) * side}% 0 {at * side}% round 7px)"
	>
		{#each options as o (o.value)}<span>{o.name}</span>{/each}
	</div>
</div>

<style>
	.seg {
		position: relative;
		display: grid;
		grid-template-columns: repeat(var(--n), 1fr);
		padding: 2px;
		border-radius: 9px;
		background: var(--bg2);
		font-weight: 500;
	}

	button,
	span {
		display: grid;
		place-items: center;
		min-height: calc(var(--ctl) - 4px);
		padding: 0 14px;
		white-space: nowrap;
		border-radius: 7px;
	}

	button {
		color: var(--ink2);
	}

	.on {
		position: absolute;
		inset: 2px;
		display: grid;
		grid-template-columns: repeat(var(--n), 1fr);
		background: var(--ink);
		color: var(--on-ink);
		pointer-events: none;
		transition: clip-path var(--t2) var(--e);
	}

	@media (max-width: 820px) {
		button,
		span {
			padding: 0 6px;
		}
	}
</style>

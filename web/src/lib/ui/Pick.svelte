<!-- One of many, by the platform's own menu. -->
<script lang="ts" generics="T extends string">
	import Icon from './Icon.svelte';

	let {
		label,
		value,
		options,
		change
	}: {
		label: string;
		value: T;
		options: readonly { value: T; name: string }[];
		change: (value: T) => void;
	} = $props();
</script>

<label class="pick">
	<span>{label}</span>
	<select {value} onchange={(e) => change(e.currentTarget.value as T)}>
		{#each options as o (o.value)}<option value={o.value}>{o.name}</option>{/each}
	</select>
	<Icon name="down" size={16} />
</label>

<style>
	.pick {
		position: relative;
		display: inline-flex;
		align-items: center;
		min-width: 0;
		min-height: var(--ctl);
		padding-left: 12px;
		border-radius: var(--r1);
		box-shadow: inset 0 0 0 1px var(--rule2);
	}

	span {
		color: var(--mute);
		white-space: nowrap;
	}

	select {
		appearance: none;
		flex: 1;
		min-width: 0;
		height: var(--ctl);
		padding: 0 32px 0 7px;
		font-weight: 500;
		text-overflow: ellipsis;
		cursor: pointer;
		border-radius: var(--r1);
	}

	option {
		background: var(--panel);
		color: var(--ink);
	}

	.pick > :global(svg) {
		position: absolute;
		right: 10px;
		pointer-events: none;
	}

	@media (max-width: 820px) {
		select {
			font-size: 16px;
		}
	}
</style>

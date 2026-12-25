<!-- Says that the screen may be old, once it is. -->
<script lang="ts">
	import { age } from '#lib/stream/age.svelte.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
</script>

{#if age.old && fleet.ready}
	<p class="stale" role="status"><i></i>{age.text}</p>
{/if}

<style>
	.stale {
		display: flex;
		align-items: baseline;
		gap: 9px;
		padding: 10px 14px;
		margin: 4px 0 12px;
		border-radius: var(--r1);
		background: var(--bg2);
		color: var(--ink2);
		font-size: 14px;
	}

	i {
		flex: none;
		width: 8px;
		height: 8px;
		background: var(--warn);
		transform: rotate(45deg);
	}

	@media (min-width: 821px) {
		.stale {
			margin: 0;
			padding: 8px 10px;
			font-size: 13px;
		}
	}
</style>

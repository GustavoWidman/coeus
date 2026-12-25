<!-- One of a machine's vitals in a row of numbers, loud only once it runs short. -->
<script lang="ts">
	let { share }: { share: number | undefined } = $props();
</script>

<span class:high={share !== undefined && share > 0.85}>
	{share === undefined ? '' : `${Math.round(share * 100)}%`}
</span>

<style>
	span {
		text-align: right;
		color: var(--mute);
	}

	.high {
		color: var(--ink);
		font-weight: 600;
	}
</style>

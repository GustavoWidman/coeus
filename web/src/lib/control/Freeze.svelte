<!-- How long to freeze a machine for, and why. -->
<script lang="ts">
	import { moment } from '#lib/derive/format.ts';
	import Dialog from '#lib/shell/Dialog.svelte';
	import { now } from '#lib/time/now.svelte.ts';
	import type { MachineCard } from '#lib/wire/types.ts';
	import Act from './Act.svelte';
	import { freeze } from './orders.svelte.ts';
	import Seg from './Seg.svelte';

	let { card, close }: { card: MachineCard; close: () => void } = $props();
	const { host, state: at } = $derived(card);

	const HOURS = [
		{ value: '1', name: '1 h' },
		{ value: '4', name: '4 h' },
		{ value: '12', name: '12 h' },
		{ value: '24', name: '1 day' }
	] as const;
	let hours = $state<(typeof HOURS)[number]['value']>('4');
	let reason = $state('');

	const until = $derived(moment(now.ms + Number(hours) * 36e5, now.ms));

	async function send() {
		const said = await freeze(host, Number(hours) * 60, reason.trim() || null);
		close();
		return said;
	}
</script>

<Dialog title="freeze {host}" {close}>
	<Seg label="for how long" options={HOURS} bind:value={hours} />
	<p class="sub">
		It takes no deployment, rollback or reboot until {until}{at?.follow && !at.follow.paused
			? ', and catches up then'
			: ''}.
		{#if at?.running || at?.next}What it already took on runs to its end first.{/if}
	</p>
	<input
		bind:value={reason}
		placeholder="why, if you like"
		aria-label="why"
		maxlength="200"
		autocomplete="off"
	/>

	{#snippet foot()}
		<Act
			act="freeze {host}"
			label="freeze {host}"
			run={send}
			pending="freezing"
			done="frozen"
			primary
			wide
			here
		/>
	{/snippet}
</Dialog>

<style>
	.sub {
		margin: 10px 0 20px;
	}

	input {
		width: 100%;
		height: var(--ctl);
		padding: 0 12px;
		border-radius: var(--r1);
		box-shadow: inset 0 0 0 1px var(--rule2);
		font-size: 16px;
	}

	/* a longer day must not move what is under it */
	@media (max-width: 820px) {
		.sub {
			min-height: 2.9em;
		}
	}
</style>

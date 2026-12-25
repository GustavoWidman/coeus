<!-- Finds a machine, a deployment or something to do, from the keyboard. -->
<script lang="ts">
	import { orders } from '#lib/control/orders.svelte.ts';
	import { sheet } from '#lib/control/sheet.svelte.ts';
	import { result, standing } from '#lib/derive/deployment.ts';
	import { ago } from '#lib/derive/format.ts';
	import type { State } from '#lib/derive/job.ts';
	import { status } from '#lib/derive/machine.ts';
	import { pin, title } from '#lib/derive/source.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { go } from '#lib/nav/router.svelte.ts';
	import type { Route } from '#lib/nav/routes.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';

	let { close }: { close: () => void } = $props();

	interface Item {
		id: string;
		name: string;
		side: string;
		state?: State;
		share?: number;
		/** what a person may type for it besides its name */
		also?: string;
		run: () => void;
	}

	let query = $state('');
	let at = $state(0);
	const id = $props.id();
	const to = (route: Route) => () => go(route);

	const items = $derived.by((): Item[] => {
		const { machines } = fleet;
		const places: Item[] = [
			{ id: 'fleet', name: 'fleet', side: 'screen', run: to({ screen: 'fleet' }) },
			{ id: 'all', name: 'deployments', side: 'screen', run: to({ screen: 'deployments' }) },
			{ id: 'settings', name: 'settings', side: 'screen', run: to({ screen: 'settings' }) }
		];
		const found = machines.map((card): Item => {
			const s = status(card, fleet.progress[card.host], now.ms);
			return {
				id: `machine ${card.host}`,
				name: card.host,
				side: s.line,
				state: s.state,
				share: s.share,
				run: to({ screen: 'machine', host: card.host })
			};
		});
		const running = machines.flatMap((card): Item[] => {
			const job = card.state?.running;
			if (!job) return [];
			const { host } = card;
			return [
				{
					id: `log ${host}`,
					name: `log of ${host}`,
					side: `job ${job.id}`,
					run: to({ screen: 'job', host, job: job.id })
				}
			];
		});
		const acts: Item[] = orders.on
			? [
					{ id: 'deploy', name: 'deploy', side: 'pick what and where', run: () => sheet.open() },
					...machines
						.filter((m) => m.link.kind === 'connected')
						.map((m) => ({
							id: `deploy ${m.host}`,
							name: `deploy to ${m.host}`,
							side: 'pick what',
							run: () => sheet.open({ hosts: [m.host] })
						}))
				]
			: [];
		const past = fleet.deployments.map((d): Item => {
			const s = standing(d, () => ({}), now.ms);
			return {
				id: `order ${d.order}`,
				name: title(d.source, fleet.commits),
				side: `${result(d, s)}, ${ago(d.ordered_at, now.ms)}`,
				state: s.state,
				also: pin(d.source),
				run: to({ screen: 'deployment', order: d.order })
			};
		});
		return [...found, ...running, ...acts, ...places, ...past];
	});

	/** every word has to be somewhere in it; a name that starts with the first comes first */
	const shown = $derived.by(() => {
		const words = query.toLowerCase().split(/\s+/).filter(Boolean);
		if (!words.length) return items.slice(0, 9);
		const hits = items.filter((i) => {
			const text = `${i.name} ${i.also ?? ''} ${i.side}`.toLowerCase();
			return words.every((w) => text.includes(w));
		});
		const rank = (i: Item) => (i.name.toLowerCase().startsWith(words[0]) ? 0 : 1);
		return hits.sort((a, b) => rank(a) - rank(b)).slice(0, 9);
	});

	function run(item: Item | undefined) {
		if (!item) return;
		close();
		item.run();
	}

	function keys(e: KeyboardEvent) {
		if (e.isComposing) return;
		const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
		if (by) at = (at + by + shown.length) % Math.max(1, shown.length);
		else if (e.key === 'Enter') run(shown[at]);
		else return;
		e.preventDefault();
	}

	const open = (dialog: HTMLDialogElement) => dialog.showModal();
	let el: HTMLDialogElement;
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog
	bind:this={el}
	aria-label="find or do"
	{@attach open}
	onclose={close}
	onclick={(e) => e.target === el && close()}
>
	<div class="field">
		<Icon name="search" />
		<input
			bind:value={query}
			oninput={() => (at = 0)}
			onkeydown={keys}
			placeholder="find or do"
			role="combobox"
			aria-expanded="true"
			aria-controls="{id}-list"
			aria-activedescendant={shown[at] ? `${id}-${at}` : undefined}
			aria-label="find or do"
			autocomplete="off"
			spellcheck="false"
		/>
	</div>
	<ul id="{id}-list" role="listbox" aria-label="results">
		{#each shown as item, i (item.id)}
			<!-- the field keeps the focus and moves through these -->
			<li
				id="{id}-{i}"
				role="option"
				aria-selected={i === at}
				onpointermove={() => (at = i)}
				onclick={() => run(item)}
			>
				{#if item.state}<Glyph state={item.state} share={item.share} />{:else}<span class="none"
					></span>{/if}
				<b>{item.name}</b><span class="sub">{item.side}</span>
			</li>
		{:else}
			<li class="nothing sub">Nothing by that name.</li>
		{/each}
	</ul>
</dialog>

<style>
	dialog {
		width: min(600px, calc(100vw - 32px));
		margin: 14vh auto auto;
		border-radius: var(--r2);
		box-shadow: var(--lift);
		overflow: hidden;
	}

	.field {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 0 16px;
		border-bottom: 1px solid var(--rule);
		color: var(--mute);
	}

	input {
		flex: 1;
		min-width: 0;
		height: 50px;
		font-size: 16px;
		color: var(--ink);
		outline: none;
	}

	input::placeholder {
		color: var(--mute);
		opacity: 1;
	}

	ul {
		padding: 6px;
	}

	li {
		display: grid;
		grid-template-columns: 18px minmax(0, 1fr) auto;
		gap: 12px;
		align-items: center;
		min-height: 38px;
		padding: 0 10px;
		border-radius: var(--r1);
		cursor: pointer;
	}

	li[aria-selected='true'] {
		background: var(--bg2);
	}

	b {
		font-weight: 500;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.sub {
		white-space: nowrap;
	}

	.nothing {
		display: block;
		padding: 10px;
		cursor: default;
	}
</style>

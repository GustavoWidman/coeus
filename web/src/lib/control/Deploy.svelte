<!-- What to deploy, where, and how. It says in a sentence what will happen before it does. -->
<script lang="ts">
	import { ago, names, plural, short } from '#lib/derive/format.ts';
	import { behind, ready } from '#lib/derive/machine.ts';
	import { runs } from '#lib/derive/source.ts';
	import { go } from '#lib/nav/router.svelte.ts';
	import Dialog from '#lib/shell/Dialog.svelte';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import Pick from '#lib/ui/Pick.svelte';
	import type { ControlAction, ControlSource, Hostname, MachineCard } from '#lib/wire/types.ts';
	import Act from './Act.svelte';
	import { deploy, draw } from './orders.svelte.ts';
	import Seg from './Seg.svelte';
	import { sheet, type Wanted } from './sheet.svelte.ts';

	let { wanted }: { wanted: Wanted } = $props();

	const OTHER = '…';
	const takes = (card: MachineCard) => ready(card, now.ms);
	// what it opens with; what is chosen from there on is the person's
	// svelte-ignore state_referenced_locally
	const mine = wanted;
	const { hosts, source, action: asked } = mine;

	/** the refs machines follow, the one most of them do first */
	const refs = (() => {
		const all = fleet.machines.flatMap((m) => m.state?.follow?.git_ref ?? []);
		const count = (r: string) => all.filter((x) => x === r).length;
		return [...new Set(all.length ? all : ['main'])].sort((a, b) => count(b) - count(a));
	})();
	const commits = [...fleet.commits.values()]
		.sort((a, b) => b.committed_at - a.committed_at)
		.slice(0, 30);

	const key = (s: ControlSource) =>
		s.kind === 'ref' ? s.git_ref : s.kind === 'commit' ? s.rev : `generation ${s.number}`;
	let what = $state(source ? key(source) : refs[0]);
	let typed = $state('');
	let action = $state<ControlAction>(asked ?? 'switch');
	let picked = $state<Hostname[]>(hosts ?? fleet.machines.filter(takes).map((m) => m.host));

	const options = $derived([
		...refs.map((r) => ({ value: r, name: `the newest ${r}` })),
		...commits.map((c) => ({ value: c.rev, name: `${short(c.rev)} ${c.subject}` })),
		...(source && !refs.includes(what) && !fleet.commits.has(key(source))
			? [{ value: key(source), name: key(source) }]
			: []),
		{ value: OTHER, name: 'another branch or tag' }
	]);

	const chosen = $derived.by((): ControlSource | null => {
		if (what === OTHER) {
			const git_ref = typed.trim();
			return git_ref ? { kind: 'ref', git_ref } : null;
		}
		if (source && key(source) === what) return source;
		return fleet.commits.has(what)
			? { kind: 'commit', rev: what, git_ref: null }
			: { kind: 'ref', git_ref: what };
	});
	const commit = $derived(fleet.commits.get(what));

	const EXPLAINS: Record<ControlAction, string> = {
		switch: 'Builds it, switches to it now, and boots into it from then on.',
		boot: 'Builds it and leaves what runs alone until the next boot.',
		test: 'Builds it and switches to it now. The next boot goes back.',
		build: 'Builds it and lists what would change. No machine is changed.'
	};
	const VERBS: Record<ControlAction, string> = {
		switch: 'deploy to',
		boot: 'deploy at next boot to',
		test: 'test on',
		build: 'preview on'
	};
	const on = $derived(picked.length === 1 ? picked[0] : plural(picked.length, 'machine'));

	const all = $derived(fleet.machines.filter(takes).every((m) => picked.includes(m.host)));
	const toggle = (host: Hostname) =>
		(picked = picked.includes(host) ? picked.filter((h) => h !== host) : [...picked, host]);
	const flip = () => (picked = all ? [] : fleet.machines.filter(takes).map((m) => m.host));

	const says = (card: MachineCard) => {
		const { state } = card;
		if (!takes(card)) {
			const why = card.link.kind === 'connected' ? 'frozen' : 'out of reach';
			return `${why}${state?.follow && !state.follow.paused ? ', catches up later' : ''}`;
		}
		const late = behind(state);
		const job = state?.running ? 'busy, so it waits its turn' : '';
		return job || [runs(state?.deployed), late ? `${late} behind` : ''].filter(Boolean).join(', ');
	};

	/** sent again it stays one order, for as long as it asks for the same thing */
	const order = $derived((void [what, typed, action], draw()));
	async function send() {
		const sent = order;
		const said = await deploy(picked, chosen!, action, sent);
		// a sheet put away or changed in the meantime is about something else
		if (sheet.wanted === mine && order === sent) {
			sheet.close();
			go({ screen: 'deployment', order: sent });
		}
		return said;
	}
</script>

<Dialog title="deploy" close={sheet.close}>
	<div class="what">
		<Pick label="what" value={what} {options} change={(v) => (what = v)} />
		{#if what === OTHER}
			<input
				bind:value={typed}
				placeholder="branch or tag"
				aria-label="branch or tag"
				autocapitalize="off"
				autocomplete="off"
				spellcheck="false"
				{@attach (el) => el.focus()}
			/>
		{:else if commit}
			<p class="sub">
				{commit.subject}, by {commit.author}, {ago(commit.committed_at, now.ms)}
			</p>
		{/if}
	</div>

	<fieldset>
		<legend class="vh">machines</legend>
		<div class="head">
			<h3>on</h3>
			<button type="button" class="in" onclick={flip}>{all ? 'none' : 'all'}</button>
		</div>
		{#each fleet.machines as card (card.host)}
			<label class:off={!takes(card)}>
				<input
					type="checkbox"
					checked={picked.includes(card.host)}
					disabled={!takes(card)}
					onchange={() => toggle(card.host)}
				/>
				<span class="box" aria-hidden="true">
					<svg viewBox="0 0 20 20"><path d="M5 10.5l3.4 3.5L15 6.5" /></svg>
				</span>
				<b>{card.host}</b>
				<span class="sub">{says(card)}</span>
			</label>
		{/each}
	</fieldset>

	<h3>how</h3>
	<Seg
		label="how"
		options={[
			{ value: 'switch', name: 'now' },
			{ value: 'boot', name: 'next boot' },
			{ value: 'test', name: 'test' },
			{ value: 'build', name: 'preview' }
		]}
		bind:value={action}
	/>
	<p class="sub explains">{EXPLAINS[action]}</p>

	{#snippet foot()}
		<Act
			act="deploy {order}"
			label={picked.length ? `${VERBS[action]} ${on}` : 'pick a machine'}
			run={send}
			disabled={!picked.length || !chosen}
			primary
			wide
			here
		/>
		<p class="vh" role="status">{names(picked)}</p>
	{/snippet}
</Dialog>

<style>
	.what {
		display: grid;
		gap: 10px;
	}

	.what input {
		height: var(--ctl);
		padding: 0 12px;
		border-radius: var(--r1);
		box-shadow: inset 0 0 0 1px var(--rule2);
		font-size: 16px;
	}

	fieldset {
		border: 0;
		padding: 18px 0 20px;
	}

	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		min-height: var(--ctl);
	}

	.head button {
		padding: 6px 0 6px 20px;
	}

	label {
		display: grid;
		grid-template-columns: 22px auto minmax(0, 1fr);
		gap: 12px;
		align-items: center;
		min-height: var(--ctl);
		border-top: 1px solid var(--rule);
		cursor: pointer;
	}

	label b {
		font-weight: 500;
	}

	label .sub {
		text-align: right;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.off {
		cursor: default;
	}

	.off b {
		color: var(--mute);
	}

	label input {
		position: absolute;
		opacity: 0;
	}

	.box {
		display: grid;
		place-items: center;
		width: 22px;
		height: 22px;
		border-radius: 6px;
		box-shadow: inset 0 0 0 1.5px var(--rule2);
	}

	.box svg {
		width: 20px;
		fill: none;
		stroke: var(--on-ink);
		stroke-width: 2.2;
		stroke-linecap: round;
		stroke-linejoin: round;
		opacity: 0;
	}

	:checked + .box {
		background: var(--ink);
		box-shadow: none;
	}

	:checked + .box svg {
		opacity: 1;
	}

	:focus-visible + .box {
		outline: 2px solid var(--acc);
		outline-offset: 2px;
	}

	:disabled + .box {
		opacity: 0.4;
	}

	h3 {
		margin-bottom: 8px;
	}

	.head h3 {
		margin: 0;
	}

	.explains {
		margin-top: 10px;
		min-height: 2.9em;
	}
</style>

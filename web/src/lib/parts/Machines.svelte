<!-- Every machine in a row: what it runs, how its last job went, how loaded it is. -->
<script lang="ts">
	import { ago, short } from '#lib/derive/format.ts';
	import { elapsed, stateOf, went } from '#lib/derive/job.ts';
	import { behind, load, status } from '#lib/derive/machine.ts';
	import { title } from '#lib/derive/source.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { href } from '#lib/nav/routes.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import type { MachineCard } from '#lib/wire/types.ts';
	import Vital from './Vital.svelte';

	const rows = $derived(
		fleet.machines.map((card) => {
			const s = status(card, fleet.progress[card.host], now.ms);
			const late = behind(card.state);
			return {
				card,
				s,
				runs: runs(card),
				late: late === null ? '' : late ? `${late} behind` : 'current',
				last: ['running', 'frozen'].includes(s.state) ? s.line : last(card),
				...load(card, fleet.vitals[card.host])
			};
		})
	);

	/** no machine tells of its load, as none does before coeus 0.23 */
	const bare = $derived(!Object.keys(fleet.vitals).length);

	function runs({ state }: MachineCard) {
		const d = state?.deployed;
		if (!d) return { text: state?.generation ? `generation ${state.generation}` : '', mono: false };
		if (d.kind === 'git') return { text: short(d.rev), mono: true };
		return { text: title(d, fleet.commits), mono: false };
	}

	function last(card: MachineCard) {
		const job = card.state?.last_deploy;
		if (!job) return card.state ? 'nothing deployed yet' : '';
		const when = job.finished_at === null ? '' : `, ${ago(job.finished_at, now.ms)}`;
		return `${stateOf(job) === 'done' && elapsed(job, 0) < 1000 ? 'done' : went(job, now.ms)}${when}`;
	}
</script>

<div class="table" class:bare>
	<div class="head desk" aria-hidden="true">
		<span>machine</span><span>runs</span><span>last deploy</span>
		{#if !bare}
			<span class="end">cpu</span><span class="end">memory</span><span class="end">disk</span>
		{/if}
	</div>
	{#each rows as { card, s, runs, late, last, cpu, memory, disk } (card.host)}
		<a class="row" href={href({ screen: 'machine', host: card.host })}>
			<span class="who"><Glyph state={s.state} share={s.share} /><b>{card.host}</b></span>
			<span class="runs">
				<span class:mono={runs.mono}>{runs.text}</span>
				<span class="late" class:some={late.endsWith('behind')}>{late}</span>
			</span>
			<span class="last">
				<span class="desk" class:run={s.state === 'running'} class:bad={s.state === 'failed'}>
					{last}
				</span>
				<span class="phone" class:run={s.state === 'running'} class:bad={s.state === 'failed'}>
					{s.line}
				</span>
			</span>
			{#if !bare}
				<span class="desk vital"><Vital share={cpu} /></span>
				<span class="desk vital"><Vital share={memory} /></span>
				<span class="desk vital"><Vital share={disk} /></span>
			{/if}
		</a>
	{/each}
</div>

<style>
	.row {
		border-top: 1px solid var(--rule);
	}

	.who {
		display: flex;
		align-items: center;
		gap: 10px;
		min-width: 0;
	}

	b {
		font-weight: 500;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.late,
	.last {
		color: var(--mute);
	}

	.some {
		color: var(--ink);
		font-weight: 500;
	}

	.end,
	.vital {
		text-align: right;
	}

	.last .run {
		color: var(--acc-t);
	}

	@media (min-width: 821px) {
		.head,
		.row {
			display: grid;
			grid-template-columns: minmax(140px, 1.1fr) minmax(150px, 1.1fr) minmax(0, 1.8fr) repeat(
					3,
					64px
				);
			gap: 16px;
			align-items: center;
		}

		.bare .head,
		.bare .row {
			grid-template-columns: minmax(140px, 1fr) minmax(150px, 1fr) minmax(0, 1.6fr);
		}

		.head {
			padding-bottom: 7px;
			font-size: 13px;
			color: var(--mute);
		}

		.row {
			min-height: 42px;
		}

		.runs span + span {
			margin-left: 8px;
		}

		.last {
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}
	}

	@media (max-width: 820px) {
		.row {
			display: grid;
			grid-template-columns: minmax(0, 1fr) auto;
			gap: 1px 12px;
			padding: 12px 0;
		}

		.who {
			grid-area: 1 / 1;
			gap: 12px;
		}

		b {
			font-weight: 600;
		}

		.last {
			grid-area: 2 / 1;
			padding-left: 32px;
			font-size: 15px;
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}

		.runs {
			display: grid;
			grid-area: 1 / 2 / 3 / 3;
			justify-items: end;
			align-content: start;
			gap: 1px;
		}

		.late {
			font-size: 15px;
		}

		.row:active {
			opacity: 0.5;
		}
	}

	@media (hover: hover) and (min-width: 821px) {
		.row:hover b {
			text-decoration: underline;
			text-decoration-color: var(--rule2);
			text-underline-offset: 3px;
		}
	}
</style>

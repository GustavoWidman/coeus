<!-- The fleet: whether anything is wrong, what is under way, and what every machine runs. -->
<script lang="ts">
	import Act from '#lib/control/Act.svelte';
	import { cancelAll, orders } from '#lib/control/orders.svelte.ts';
	import { foremost, standing, story } from '#lib/derive/deployment.ts';
	import { ago, clock, names, plural, time } from '#lib/derive/format.ts';
	import { elapsed, eta, phase, spent, stateOf, TYPICAL } from '#lib/derive/job.ts';
	import { behind, load, status } from '#lib/derive/machine.ts';
	import { also, kind, origin, pin, runs, title } from '#lib/derive/source.ts';
	import FleetDial, { type Sector } from '#lib/dial/FleetDial.svelte';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { href } from '#lib/nav/routes.ts';
	import Machines from '#lib/parts/Machines.svelte';
	import Needs from '#lib/parts/Needs.svelte';
	import OrderRow from '#lib/parts/OrderRow.svelte';
	import Readout from '#lib/parts/Readout.svelte';
	import Vital from '#lib/parts/Vital.svelte';
	import { sheet } from '#lib/control/sheet.svelte.ts';
	import Screen from '#lib/shell/Screen.svelte';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import Lanes from '#lib/track/Lanes.svelte';
	import { width } from '#lib/ui/width.svelte.ts';

	const HOUR = 36e5;

	let peek = $state<string | null>(null);

	const machines = $derived(
		fleet.machines.map((card) => ({
			card,
			s: status(card, fleet.progress[card.host], now.ms)
		}))
	);

	const sectors = $derived(
		machines.map(({ card, s }): Sector => {
			const cut = s.job && ['failed', 'rolled back'].includes(s.state) ? s.job : null;
			const last = cut && spent(cut, 0).at(-1);
			return {
				name: card.host,
				line: s.line,
				href: href({ screen: 'machine', host: card.host }),
				stand: {
					state: s.state,
					phase: s.reading?.phase ?? (cut && phase(cut)),
					within: s.reading?.within ?? (last ? Math.min(0.9, last.ms / TYPICAL[last.phase]) : 0.6)
				}
			};
		})
	);

	const d = $derived(foremost(fleet.deployments, (d) => standing(d, fleet.look, now.ms)));
	const s = $derived(d && standing(d, fleet.look, now.ms));
	const live = $derived(s?.live ? d : undefined);
	const told = $derived(d && s && story(d, s, now.ms));
	/** its lanes are news while it runs and for an hour after */
	const fresh = $derived(!!s && (s.live || (s.ended !== null && now.ms - s.ended < HOUR)));

	/** a phone makes room for what is wrong */
	const wrong = $derived(
		machines.some((m) => m.s.state === 'failed' || m.s.state === 'rolled back')
	);

	/** what the middle of the dial says: the most pressing thing first */
	const middle = $derived.by(() => {
		if (peek) {
			const m = machines.find((m) => m.card.host === peek);
			if (!m) return null;
			const { state: st } = m.card;
			const late = behind(st);
			return {
				word: true,
				figure: peek,
				line: m.s.line,
				tint: m.s.state,
				under: [st?.deployed && `runs ${runs(st.deployed)}`, late ? `${late} behind` : '']
					.filter(Boolean)
					.join(', ')
			};
		}
		if (live && s) {
			const [first] = s.running;
			return {
				over: live.waves.length > 1 ? `wave ${s.wave} of ${live.waves.length}` : undefined,
				figure: clock(s.elapsed),
				line:
					s.running.length > 1
						? `${s.running.length} machines running`
						: first
							? `${first.row.host}, ${first.reading.builds ? `building ${first.reading.builds.done} of ${first.reading.builds.of}` : first.reading.phase}`
							: s.state === 'waiting'
								? `waiting on ${names(s.ordered.map((r) => r.host))}`
								: 'starting',
				under: s.slowest ? eta(s.slowest) : undefined,
				href: href({ screen: 'deployment', order: live.order })
			};
		}
		const busy = machines.filter((m) => m.s.state === 'running');
		if (busy.length) {
			const { card, s } = busy[0];
			return {
				figure: clock(s.job ? elapsed(s.job, now.ms) : 0),
				line: `${card.host}, ${s.line}`,
				under: s.reading ? eta(s.reading) : undefined,
				href: href({ screen: 'job', host: card.host, job: s.job!.id })
			};
		}
		if (wrong) {
			const bad = machines.filter((m) => m.s.state === 'failed' || m.s.state === 'rolled back');
			const job = bad[0].s.job!;
			return {
				word: true,
				figure: bad.every((m) => m.s.state === 'rolled back')
					? `${bad.length} rolled back`
					: `${bad.length} failed`,
				line: names(bad.map((m) => m.card.host)),
				under:
					bad.length === 1 && job.finished_at
						? `while ${phase(job)}, ${ago(job.finished_at, now.ms)}`
						: undefined,
				href: href({ screen: 'job', host: bad[0].card.host, job: job.id })
			};
		}
		const lost = machines.filter((m) => m.s.state === 'unreachable');
		if (lost.length)
			return {
				word: true,
				figure: `${lost.length} unreachable`,
				line: names(lost.map((m) => m.card.host))
			};
		const unheard = machines.filter((m) => !m.card.state);
		if (unheard.length)
			return {
				word: true,
				figure: 'connecting',
				line: names(unheard.map((m) => m.card.host))
			};
		const frozen = machines.filter((m) => m.s.state === 'frozen');
		const late = machines.filter((m) => behind(m.card.state) && !frozen.includes(m));
		if (late.length)
			return {
				word: true,
				figure: `${late.length} behind`,
				line: names(late.map((m) => m.card.host)),
				under: s?.ended ? `last deploy ${ago(s.ended, now.ms)}` : undefined
			};
		if (frozen.length)
			return {
				word: true,
				figure: `${frozen.length} frozen`,
				line: names(frozen.map((m) => m.card.host)),
				under: s?.ended ? `last deploy ${ago(s.ended, now.ms)}` : undefined
			};
		const head = machines.map((m) => m.card.state?.deployed).find((x) => x?.kind === 'git');
		return {
			word: true,
			figure: 'all current',
			line: head ? pin(head) : undefined,
			under: s?.ended ? `deployed ${ago(s.ended, now.ms)}` : undefined
		};
	});

	const recent = $derived(fleet.deployments.filter((x) => x !== d).slice(0, width.phone ? 5 : 8));
</script>

{#snippet offer()}
	{#if orders.on}
		<button class="btn" onclick={() => sheet.open()}>deploy</button>
	{/if}
{/snippet}

{#snippet subject()}
	{#if d && s && told}
		<section class="now">
			<h1>
				<a href={href({ screen: 'deployment', order: d.order })}>
					{title(d.source, fleet.commits)}
				</a>
			</h1>
			<p class="state">
				<Glyph state={s.state} share={s.slowest ? s.elapsed / (s.elapsed + s.slowest.left) : 0} />
				<span>{told.before}<b>{told.clock}</b>{told.after}</span>
			</p>
			<p class="sub">
				{#if also(d.source, fleet.commits)}<span class="mono">
						{also(d.source, fleet.commits)}
					</span>{', '}{/if}{kind(d.action, d.source)} by {origin(d.origin)} at {time(d.ordered_at)}
			</p>
		</section>
	{/if}
{/snippet}

{#snippet acts()}
	{#if orders.on}
		<div class="acts">
			{#if live && s}
				<Act
					act="cancel {live.order}"
					label="cancel deployment"
					run={() => cancelAll(live.rows)}
					pending="cancelling"
					hold
				/>
			{/if}
			<button class="btn desk" onclick={() => sheet.open()}>deploy</button>
		</div>
	{/if}
{/snippet}

<Screen title="fleet" action={offer}>
	<div class="stage">
		<div class="around">
			<div class="dial" class:less={wrong}>
				<FleetDial {sectors} label="the fleet" bind:peek>
					{#if middle}<Readout {...middle} />{/if}
				</FleetDial>
			</div>
		</div>
		<div class="tell">
			{#if !width.phone}{@render subject()}{@render acts()}{/if}
			<Needs />
			{#if width.phone}{@render subject()}{@render acts()}{/if}
		</div>
	</div>

	<section class="block">
		<h2>machines</h2>
		{#if fresh && d && s && !width.phone && d.rows.length > 1}
			<Lanes {d} standing={s} now={now.ms} tailed="208px">
				{#snippet under(row)}
					{@const st = fleet.machine(row.host)?.state}
					{@const late = behind(st ?? null)}
					<span class="runs">
						<span class:mono={st?.deployed?.kind === 'git'}>{runs(st?.deployed)}</span>
						{#if late}<b>{late} behind</b>{/if}
					</span>
				{/snippet}
				{#snippet head()}
					<span class="vitals head"><span>cpu</span><span>memory</span><span>disk</span></span>
				{/snippet}
				{#snippet tail(row)}
					{@const v = load(fleet.machine(row.host), fleet.vitals[row.host])}
					<span class="vitals">
						<Vital share={v.cpu} /><Vital share={v.memory} /><Vital share={v.disk} />
					</span>
				{/snippet}
			</Lanes>
		{:else}
			<Machines />
		{/if}
	</section>

	{#if recent.length}
		<section class="block">
			<h2>{plural(recent.length, 'earlier deployment').replace(/^\d+ /, '')}</h2>
			<ul class="orders">
				{#each recent as x (x.order)}<li><OrderRow d={x} long={!width.phone} /></li>{/each}
			</ul>
			<a class="in all" href="/deployments">all deployments</a>
		</section>
	{/if}
</Screen>

<style>
	.stage {
		display: grid;
		grid-template-columns: 420px minmax(0, 1fr);
		gap: 56px;
		align-items: start;
	}

	.tell {
		display: grid;
		gap: 22px;
		padding-top: 22px;
	}

	.now .sub {
		margin-top: 4px;
	}

	.runs {
		display: flex;
		gap: 8px;
		font-size: 13px;
		color: var(--mute);
	}

	.runs b {
		font-weight: 500;
		color: var(--ink);
	}

	.vitals {
		display: grid;
		grid-template-columns: repeat(3, 1fr);
		gap: 8px;
	}

	.head {
		padding-bottom: 6px;
		font-size: 13px;
		color: var(--mute);
		text-align: right;
	}

	.orders li {
		border-top: 1px solid var(--rule);
	}

	.all {
		display: inline-block;
		padding: 12px 0;
		font-weight: 500;
	}

	@media (max-width: 1239px) and (min-width: 821px) {
		.stage {
			grid-template-columns: 340px minmax(0, 1fr);
			gap: 32px;
		}
	}

	@media (max-width: 820px) {
		.stage {
			display: block;
		}

		/* the names around it may reach the edge of the window */
		.around {
			display: grid;
			justify-items: center;
			margin: 0 calc(-1 * var(--pad));
		}

		.dial {
			width: min(100%, 50vh);
		}

		.less {
			width: min(100%, 40vh);
		}

		.tell {
			gap: 28px;
			padding-top: 12px;
		}

		h1 {
			font-size: 24px;
		}
	}
</style>

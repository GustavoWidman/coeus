<!--
	One job, on one clock: how it stands, its phases and builds along the time it took, and its
	log. The log is the last thing on the page and scrolls with it, and where it stands shows on
	the clock, which takes it anywhere else.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import Act from '#lib/control/Act.svelte';
	import { again, cancel, orders, retry } from '#lib/control/orders.svelte.ts';
	import { job as jobs } from '#lib/data/job.svelte.ts';
	import { known } from '#lib/data/known.ts';
	import { diff as diffs } from '#lib/data/past.ts';
	import { ago, amount, clock, short, time } from '#lib/derive/format.ts';
	import {
		cause,
		doing,
		elapsed,
		eta,
		phase,
		read,
		stateOf,
		usual,
		went
	} from '#lib/derive/job.ts';
	import { past, unheard } from '#lib/derive/machine.ts';
	import { also, changes, kind, origin, title } from '#lib/derive/source.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import JobDial from '#lib/dial/JobDial.svelte';
	import MiniDial from '#lib/dial/MiniDial.svelte';
	import Dock from '#lib/log/Dock.svelte';
	import Log from '#lib/log/Log.svelte';
	import Search from '#lib/log/Search.svelte';
	import Tools from '#lib/log/Tools.svelte';
	import { View } from '#lib/log/view.svelte.ts';
	import { nav } from '#lib/nav/router.svelte.ts';
	import { href, type Route } from '#lib/nav/routes.ts';
	import Cause from '#lib/parts/Cause.svelte';
	import Packages from '#lib/parts/Packages.svelte';
	import Readout from '#lib/parts/Readout.svelte';
	import Screen from '#lib/shell/Screen.svelte';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import { reach, segments, type Axis } from '#lib/track/axis.ts';
	import Bar from '#lib/track/Bar.svelte';
	import Builds from '#lib/track/Builds.svelte';
	import Ruler from '#lib/track/Ruler.svelte';
	import Scrub from '#lib/track/Scrub.svelte';
	import { width } from '#lib/ui/width.svelte.ts';
	import type { DeploymentView, Hostname } from '#lib/wire/types.ts';

	// the screen is made anew for another job
	const { host, job: id, line } = nav.route as Extract<Route, { screen: 'job' }>;
	const on = host as Hostname;
	const data = jobs(host, id);
	$effect(() => data.open());

	const card = $derived(fleet.machine(host));
	/** its report has the last word once it is over, and the stream is ahead until then */
	const job = $derived.by(() => {
		const told = data.report?.job;
		if (told?.state.kind === 'finished') return told;
		return known(host, id) ?? told ?? null;
	});
	const usually = $derived(usual(card?.state ? past(card.state) : []));
	const lost = $derived(unheard(card, job));
	/** its clock stands where its machine was last heard of */
	const at = $derived(lost ?? now.ms);
	const reading = $derived(job && !lost ? read(job, fleet.progress[on], usually, at) : null);
	const is = $derived(!job ? 'waiting' : lost ? 'unreachable' : stateOf(job));
	const live = $derived(is === 'running');
	const builds = $derived(data.report?.builds ?? []);

	const started = $derived(job?.phases[0]?.started_at ?? job?.started_at ?? 0);
	const stretch = reach();
	const axis: Axis = $derived.by(() => {
		const took = Math.max(1000, (job?.finished_at ?? at) - started);
		return { from: started, to: started + stretch(took + (reading?.left ?? 0), live) };
	});
	const bars = $derived(job ? segments(job, reading, usually, at) : []);
	let wide = $state(600);

	let clocks = $state(0);
	let tools = $state(0);
	const view = new View(data, () =>
		width.phone ? { top: 52, bottom: 116 } : { top: clocks + tools, bottom: 0 }
	);
	const stands = $derived(view.reached ? view.at : null);

	// an address that names a line opens the log there
	if (line !== undefined && !nav.returned) view.pick(line, true);
	const here = nav.route;
	$effect(() => {
		const to = nav.route;
		if (to !== here && to.screen === 'job' && to.line !== undefined && !nav.returned)
			untrack(() => view.pick(to.line!, true));
	});

	let searching = $state(false);
	let search = $state<Search>();
	$effect(() => search?.focus());
	const stop = () => {
		view.search('');
		searching = false;
	};

	const why = $derived(data.report?.cause ?? null);
	const wrong = $derived(is === 'failed' || is === 'rolled back');
	const broke = $derived.by(() => {
		const last = job?.phases.at(-1);
		return wrong && last ? (last.ended_at ?? job!.finished_at ?? started) - started : undefined;
	});

	const packages = $derived(
		job?.diff?.changes && job.state.kind === 'finished' ? diffs(host, id) : null
	);
	$effect(() => void packages?.load(Infinity));

	const lines = $derived.by(() => {
		if (!job) return null;
		if (reading) return { state: doing(reading), after: `, ${eta(reading)}` };
		if (lost) return { state: `lost touch with ${host}`, after: ` ${ago(lost, now.ms)}` };
		if (is === 'waiting') return { state: 'waiting for its turn', after: '' };
		const when = job.finished_at === null ? '' : `, ${ago(job.finished_at, now.ms)}`;
		return { state: went(job, now.ms), after: when };
	});
	/** running it again would take the machine back, not where it is */
	const older = $derived(
		!!job &&
			changes(job.action) &&
			(job.source.kind === 'generation' || card?.state?.last_deploy?.id !== id)
	);
	/** what a machine catches up with is no order of its own, but part of the one it missed */
	const order = $derived.by(() => {
		if (job?.origin.kind !== 'follow') return job?.order;
		const has = (d: DeploymentView) => d.rows.some((r) => r.host === host && r.job?.id === id);
		return fleet.deployments.find(has)?.order;
	});
	const fetched = $derived(data.report?.downloads);
</script>

{#snippet find()}
	<Search bind:this={search} {view} close={stop} />
{/snippet}

{#snippet acts()}
	{#if job && orders.on}
		{#if live || is === 'waiting'}
			<Act
				act="cancel {host} {id}"
				label="cancel job"
				run={() => cancel(on, id)}
				pending="cancelling"
				disabled={reading?.phase === 'activating' || reading?.phase === 'verifying'}
				hold
			/>
		{:else if !lost && !wrong && again(job.source)}
			<Act act="again {host} {id}" label="run it again" run={() => retry(on, job)} hold={older} />
		{/if}
	{/if}
{/snippet}

<Screen title="{host}, job {id}" dock bar={searching ? find : undefined}>
	{#if data.gone && !job}
		<h1>{host}, job {id}</h1>
		<p class="sub gone">
			{host} keeps no such job.
			<a class="in" href={href({ screen: 'machine', host })}>See the ones it keeps.</a>
		</p>
	{:else}
		<header>
			{#if !width.phone}
				<MiniDial segments={bars} text={job ? clock(elapsed(job, at)) : ''} size={112} />
			{/if}
			<div class="what">
				<h1><a href={href({ screen: 'machine', host })}>{host}</a>, job {id}</h1>
				{#if job && lines}
					<p class="state">
						<Glyph state={is} share={reading?.within} />
						<span><b class:run={live}>{lines.state}</b>{lines.after}</span>
					</p>
					<p class="sub">
						{#if order}<a class="in" href={href({ screen: 'deployment', order })}>
								{title(job.source, fleet.commits)}
							</a>{:else}{title(
								job.source,
								fleet.commits
							)}{/if}{#if also(job.source, fleet.commits)}, <span class="mono">
								{also(job.source, fleet.commits)}
							</span>{/if}
					</p>
					<p class="sub">
						{kind(job.action, job.source)} by {origin(job.origin)} at {time(
							job.ordered_at
						)}{#if fetched?.bytes}, {amount(fetched.bytes)} downloaded{/if}
					</p>
				{/if}
			</div>
			<div class="acts">{@render acts()}</div>
		</header>

		{#if width.phone && live && job && reading}
			<div class="big">
				<JobDial {job} {reading} {usually} label="{host} is {doing(reading)}">
					<Readout
						figure={clock(elapsed(job, now.ms))}
						line={doing(reading)}
						tint="running"
						under={eta(reading)}
					/>
				</JobDial>
			</div>
		{/if}

		{#if job && wrong && (why || cause(job))}
			<div class="block">
				<Cause
					host={on}
					{job}
					cause={why}
					at={broke}
					show={why?.line == null ? undefined : () => view.pick(why.line, true)}
				/>
			</div>
		{/if}

		{#if packages?.value?.changes.length}
			<Packages changes={packages.value.changes} first={width.phone ? 3 : 5} />
		{/if}

		{#if job && job.started_at !== null}
			<section class="block chart">
				{#if width.phone}
					<h2>log</h2>
				{:else}
					<div class="clock" bind:clientHeight={clocks}>
						<div class="grid">
							<span class="sub">time</span>
							<div bind:clientWidth={wide}>
								<Scrub {axis} at={stands} seek={(t, back) => view.seek(t, back)}>
									<Ruler {axis} width={wide} now={stands ?? (live ? now.ms : null)} />
									<Bar {axis} segments={bars} width={wide} />
									{#if stands !== null}
										<span
											class="here"
											style:left="{(100 * (stands - axis.from)) / (axis.to - axis.from)}%"
										>
											{clock(stands - axis.from)}
										</span>
									{/if}
								</Scrub>
							</div>
							<b class="took">{clock(elapsed(job, at))}</b>
						</div>
					</div>
					{#if builds.length}
						<div class="builds">
							<Builds
								{axis}
								{builds}
								now={at}
								picked={view.show.from}
								pick={(from) => view.set({ from })}
							/>
						</div>
					{/if}
					<div class="tools" style:top="{clocks}px" bind:clientHeight={tools}>
						<Tools {view} />
					</div>
				{/if}
				<Log {view} started={axis.from} />
			</section>
		{:else if job}
			<p class="block sub">
				{is === 'waiting'
					? `It starts once ${host} is done with the job before it.`
					: 'It never started, so it has no log.'}
			</p>
		{:else}
			{#if data.problem}<p class="block sub">It could not be read: {data.problem}.</p>
			{:else}<p class="block sub slow">reading the job</p>{/if}
		{/if}
	{/if}
</Screen>
{#if width.phone && job?.started_at != null}
	<Dock {view} {axis} segments={bars} {builds} search={() => (searching = true)} />
{/if}

<style>
	header {
		display: flex;
		align-items: center;
		gap: 24px;
	}

	.what {
		flex: 1;
		min-width: 0;
	}

	header .acts {
		align-self: flex-start;
	}

	.gone {
		margin-top: 8px;
	}

	.chart {
		--name: 176px;
		--tail: 104px;
	}

	.clock,
	.tools {
		position: sticky;
		z-index: 2;
		background: var(--bg);
	}

	.clock {
		top: 0;
		z-index: 3;
		padding: 12px 0 8px;
	}

	.tools {
		padding: 8px 0 12px;
	}

	.grid {
		display: grid;
		grid-template-columns: var(--name) minmax(0, 1fr) var(--tail);
		gap: 20px;
		align-items: end;
	}

	.took {
		text-align: right;
		font-weight: 600;
	}

	.grid > :first-child,
	.took {
		line-height: 26px;
	}

	.here {
		position: absolute;
		z-index: 1;
		top: -4px;
		padding: 0 6px;
		border-radius: 5px;
		background: var(--ink);
		color: var(--on-ink);
		font-size: 13px;
		font-weight: 600;
		line-height: 21px;
		transform: translateX(-50%);
		pointer-events: none;
	}

	.builds {
		padding: 4px 0 8px;
	}

	@media (max-width: 820px) {
		header {
			display: block;
		}

		h1 {
			font-size: 26px;
		}

		header .acts:not(:empty) {
			margin-top: 16px;
		}

		.big {
			width: min(100%, 44vh);
			margin: 8px auto -8px;
		}

		.chart h2 {
			margin-bottom: 4px;
		}
	}
</style>

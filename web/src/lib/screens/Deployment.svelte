<!-- One deployment: what each machine did with it and when, why any failed, what it brought. -->
<script lang="ts">
	import { untrack } from 'svelte';
	import Act from '#lib/control/Act.svelte';
	import { cancelAll, orders } from '#lib/control/orders.svelte.ts';
	import { deployment, report } from '#lib/data/past.ts';
	import { follows, standing, story, verdict, worked } from '#lib/derive/deployment.ts';
	import { ago, clock, plural, short, time } from '#lib/derive/format.ts';
	import { elapsed, eta, read, stateOf, usual } from '#lib/derive/job.ts';
	import { past, unheard } from '#lib/derive/machine.ts';
	import { also, kind, origin, title } from '#lib/derive/source.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import MiniDial from '#lib/dial/MiniDial.svelte';
	import { go, nav } from '#lib/nav/router.svelte.ts';
	import { href, type Route } from '#lib/nav/routes.ts';
	import Cause from '#lib/parts/Cause.svelte';
	import Packages from '#lib/parts/Packages.svelte';
	import Screen from '#lib/shell/Screen.svelte';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import { segments } from '#lib/track/axis.ts';
	import Lanes from '#lib/track/Lanes.svelte';
	import { width } from '#lib/ui/width.svelte.ts';
	import type { DeploymentRow } from '#lib/wire/types.ts';

	/** how many failures are told in full; a fleet that fails as one has one reason */
	const READ = 4;
	/** what did not come is asked for again after this long */
	const AGAIN = 5000;

	const { order } = nav.route as Extract<Route, { screen: 'deployment' }>;
	const kept = deployment(order);
	const d = $derived(
		fleet.deployments.find((x) => x.order === order) ?? kept.value?.deployment ?? null
	);

	const s = $derived(d && standing(d, fleet.look, now.ms));
	const told = $derived(d && s && story(d, s, now.ms));
	const what = $derived(d && kind(d.action, d.source));

	// what it changes is known machine by machine, as their jobs end
	const ended = $derived(d?.rows.filter((r) => r.job?.state.kind === 'finished').length ?? 0);
	$effect(() => {
		void ended;
		void kept.load();
	});
	$effect(() => {
		if (!kept.problem || kept.problem.gone) return;
		const timer = setTimeout(() => void kept.load(), AGAIN);
		return () => clearTimeout(timer);
	});

	const broken = $derived(
		(s?.failed ?? []).flatMap((row, i) =>
			row.job ? [{ row, job: row.job, log: i < READ ? report(row.host, row.job.id) : null }] : []
		)
	);
	const which = $derived(broken.map(({ row, job }) => `${row.host}/${job.id}`).join(' '));
	$effect(() => {
		void which;
		untrack(() => broken.forEach(({ log }) => void log?.load(Infinity)));
	});
	const same = $derived(kept.value && !d?.rows.some((r) => r.job?.diff?.changes));
	const commits = $derived(
		(d?.commits ?? []).map((rev) => ({ rev, commit: fleet.commits.get(rev) }))
	);

	/** a phone reads a deployment as its waves, one under the other */
	const waves = $derived.by(() => {
		if (!d || !s) return [];
		const out = d.waves.map((w, i) => ({
			name: w.name ?? (d.waves.length > 1 ? `wave ${i + 1}` : ''),
			rows: d.rows.filter((r) => r.wave === i)
		}));
		const later = d.rows.filter(follows);
		return later.length ? [...out, { name: 'on their own', rows: later }] : out;
	});

	function cell(row: DeploymentRow) {
		const { job } = row;
		const card = fleet.machine(row.host);
		const usually = usual(card?.state ? past(card.state) : []);
		const since = unheard(card, job);
		const at = since ?? now.ms;
		const reading = job && !since ? read(job, fleet.progress[row.host], usually, at) : null;
		const is = since ? 'unreachable' : verdict(row);
		return {
			segments: job ? segments(job, reading, usually, at) : [],
			text: worked(job) ? clock(elapsed(job, at)) : '',
			is,
			line: reading ? reading.phase : is === 'waiting' && follows(row) ? 'later' : is
		};
	}
	const to = (r: DeploymentRow) =>
		r.job
			? href({ screen: 'job', host: r.host, job: r.job.id })
			: href({ screen: 'machine', host: r.host });
</script>

<Screen title={d ? title(d.source, fleet.commits) : 'deployment'}>
	{#if !d || !s || !told}
		<h1>deployment</h1>
		{#if kept.problem?.gone}<p class="sub empty">No machine remembers this one.</p>
		{:else if kept.problem}<p class="sub empty">It could not be read: {kept.problem.text}.</p>
		{:else}<p class="sub empty slow">reading the deployment</p>{/if}
	{:else}
		<header>
			<div>
				<h1>{title(d.source, fleet.commits)}</h1>
				<p class="state">
					<Glyph state={s.state} share={s.slowest ? s.elapsed / (s.elapsed + s.slowest.left) : 0} />
					<span>
						{told.before}<b>{told.clock}</b>{told.after}{#if s.slowest}, {eta(s.slowest)}{/if}
					</span>
				</p>
				<p class="sub">
					{#if also(d.source, fleet.commits)}<span class="mono">
							{also(d.source, fleet.commits)}
						</span>{', '}{/if}{what} by {origin(d.origin)} at {time(d.ordered_at)}
				</p>
			</div>
			{#if orders.on && s.live}
				<Act
					act="cancel {d.order}"
					label="cancel {what === 'preview' ? 'preview' : 'deployment'}"
					run={() => cancelAll(d.rows)}
					pending="cancelling"
					hold
				/>
			{/if}
		</header>

		{#if width.phone}
			<div class="waves">
				{#each waves as w, i (i)}
					<section>
						{#if w.name}<h2>{w.name}</h2>{/if}
						<ul>
							{#each w.rows as row (row.host)}
								{@const c = cell(row)}
								<li>
									<a href={to(row)}>
										<MiniDial segments={c.segments} text={c.text} />
										<b>{row.host}</b>
										<span class="sub">
											{#if ['failed', 'rolled back', 'unreachable'].includes(c.is)}<Glyph
													state={c.is}
													size={15}
												/>{/if}<span class:run={c.is === 'running'}>{c.line}</span>
										</span>
									</a>
								</li>
							{/each}
						</ul>
					</section>
				{/each}
			</div>
		{:else}
			<section class="block">
				<Lanes {d} standing={s} now={now.ms} tailed="112px">
					{#snippet tail(row)}
						<span class="sub">
							{worked(row.job) && row.wave !== null ? clock(elapsed(row.job, now.ms)) : ''}
						</span>
					{/snippet}
				</Lanes>
			</section>
		{/if}

		{#if broken.length}
			<section class="block causes">
				{#each broken as { row, job, log } (row.host)}
					{@const why = log?.value?.cause}
					{@const line = why?.line}
					<div>
						<h2>
							<a class="in" href={to(row)}>{row.host}, job {job.id}</a>
						</h2>
						<Cause
							host={row.host}
							{job}
							cause={why}
							show={line == null
								? undefined
								: () => go({ screen: 'job', host: row.host, job: job.id, line })}
						/>
					</div>
				{/each}
			</section>
		{/if}

		{#if commits.length}
			<section class="block">
				<h2>{plural(commits.length, 'commit')}</h2>
				<ul class="commits">
					{#each commits as { rev, commit } (rev)}
						<li>
							<b>{commit?.subject ?? 'a commit no machine has fetched'}</b>
							<span class="sub">
								<span class="mono">{short(rev)}</span>{#if commit}, {commit.author}, {ago(
										commit.committed_at,
										now.ms
									)}{/if}
							</span>
						</li>
					{/each}
				</ul>
			</section>
		{/if}

		{#if kept.value?.changes.length}
			<Packages changes={kept.value.changes} first={width.phone ? 6 : 12} />
		{:else if same && s.state === 'done' && what !== 'rollback'}
			<section class="block">
				<h2>packages</h2>
				<p class="sub">Every machine ran the same packages before.</p>
			</section>
		{/if}
	{/if}
</Screen>

<style>
	header {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 24px;
	}

	.empty {
		margin-top: 8px;
	}

	.causes {
		display: grid;
		gap: 24px;
	}

	.causes h2 {
		margin-bottom: 10px;
	}

	.commits li {
		padding: 10px 0;
		border-top: 1px solid var(--rule);
	}

	.commits b {
		font-weight: 500;
	}

	.commits .sub {
		display: block;
		overflow-wrap: anywhere;
	}

	@media (max-width: 820px) {
		header {
			display: grid;
			gap: 16px;
		}

		h1 {
			font-size: 26px;
		}

		.waves {
			display: grid;
			gap: 24px;
			padding-top: 28px;
		}

		.waves h2 {
			margin-bottom: 12px;
		}

		.waves ul {
			display: grid;
			grid-template-columns: repeat(3, minmax(0, 1fr));
			gap: 20px 10px;
		}

		.waves a {
			display: grid;
			justify-items: center;
			text-align: center;
		}

		.waves a:active {
			opacity: 0.5;
		}

		.waves b {
			margin-top: 8px;
			font-weight: 500;
		}

		.waves .sub {
			display: flex;
			align-items: center;
			gap: 5px;
			font-size: 15px;
		}
	}
</style>

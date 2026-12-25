<!--
	What waits for a person: machines whose deploy failed, with why and what to press, then the
	quieter things. It is there only while something is.
-->
<script lang="ts">
	import Act from '#lib/control/Act.svelte';
	import { again, deploy, orders, retry } from '#lib/control/orders.svelte.ts';
	import { standing, verdict } from '#lib/derive/deployment.ts';
	import { ago, names, short } from '#lib/derive/format.ts';
	import { cause, phase, stateOf } from '#lib/derive/job.ts';
	import { behind, reboots, status } from '#lib/derive/machine.ts';
	import { changes, title } from '#lib/derive/source.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { href } from '#lib/nav/routes.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import type { JobCard, MachineCard, MachineState } from '#lib/wire/types.ts';

	const WEEK = 7 * 864e5;

	const failed = (job: JobCard | null) =>
		!!job && ['failed', 'rolled back'].includes(stateOf(job)) && changes(job.action);

	interface Broken {
		card: MachineCard;
		/** the deploy that failed */
		job: JobCard;
		/** another go at it, under way */
		trying: { job: JobCard; line: string; share: number } | null;
	}
	const broken = $derived(
		fleet.machines.flatMap((card): Broken[] => {
			const s = status(card, fleet.progress[card.host], now.ms);
			const last = card.state?.last_deploy ?? null;
			if (s.state === 'failed' || s.state === 'rolled back')
				return s.job ? [{ card, job: s.job, trying: null }] : [];
			// while a machine tries again, what it tries to get over stays in view
			const running = card.state?.running;
			if (s.state === 'running' && running && changes(running.action) && failed(last))
				return [{ card, job: last!, trying: { job: running, line: s.line, share: s.share } }];
			return [];
		})
	);

	/** the newest preview, if it did not build */
	const preview = $derived.by(() => {
		const d = fleet.deployments.find((d) => !changes(d.action));
		if (!d || now.ms - d.ordered_at > WEEK) return null;
		const s = standing(d, () => ({}), now.ms);
		if (s.state !== 'failed') return null;
		const why = s.failed.map((r) => r.job && cause(r.job)).find(Boolean);
		return { d, why, rows: s.failed, ended: s.ended ?? d.ordered_at };
	});
	const waiting = $derived(fleet.machines.filter((m) => reboots(m.state)));

	export const any = () => broken.length + waiting.length > 0 || !!preview;

	const still = (s: MachineState | null) => {
		if (!s) return '';
		const runs = s.deployed?.kind === 'git' ? short(s.deployed.rev) : null;
		const late = behind(s);
		return [runs && `Still runs ${runs}`, late && `${late} behind`].filter(Boolean).join(', ');
	};
	const at = (card: MachineCard, job: JobCard) =>
		href({ screen: 'job', host: card.host, job: job.id });
</script>

{#if broken.length || preview || waiting.length}
	<section class="needs">
		<h2>needs you</h2>
		<ul>
			{#each broken as { card, job, trying } (card.host)}
				<li class="alert">
					{#if trying}
						<h3><Glyph state="running" share={trying.share} />{card.host} tries again</h3>
						<p class="sub">
							<a class="in" href={at(card, trying.job)}>Job {trying.job.id}</a> is {trying.line}.
							Job {job.id}
							failed: {cause(job)}
						</p>
					{:else}
						<h3>
							<Glyph state={stateOf(job)} />{card.host}
							{stateOf(job) === 'failed' ? `failed while ${phase(job)}` : 'was rolled back'}
						</h3>
						<p class="why">{cause(job)}</p>
						{#if still(card.state)}<p class="sub">{still(card.state)}.</p>{/if}
						<div class="acts">
							{#if orders.on && again(job.source)}
								<Act
									act="retry {card.host}"
									label="retry {card.host}"
									run={() => retry(card.host, job)}
									primary
								/>
							{/if}
							<a class="btn" href={at(card, job)}>open job {job.id}</a>
						</div>
					{/if}
				</li>
			{/each}
			{#if preview}
				{@const { d, why, rows, ended } = preview}
				{@const source = again(d.source)}
				<li class="alert">
					<h3>
						<Glyph state="failed" /><span>{title(d.source, fleet.commits)} does not build</span>
					</h3>
					{#if why}<p class="why">{why}</p>{/if}
					<p class="sub">
						A preview for {names(rows.map((r) => r.host))}, {ago(ended, now.ms)}. No machine was
						changed.
					</p>
					<div class="acts">
						{#if orders.on && source}
							<Act
								act="preview {d.order}"
								label="preview again"
								run={() =>
									deploy(
										d.rows.filter((r) => verdict(r) === 'failed').map((r) => r.host),
										source,
										'build'
									)}
							/>
						{/if}
						<a class="btn" href={href({ screen: 'deployment', order: d.order })}>
							open the preview
						</a>
					</div>
				</li>
			{/if}
			{#each waiting as card (card.host)}
				<li>
					<a class="quiet" href={href({ screen: 'machine', host: card.host })}>
						<i></i>
						<span>
							<b>{card.host}</b> waits for a reboot
							<span class="sub">
								{card.state!.reboot_required ? 'to run its new kernel' : 'to run what was deployed'}
							</span>
						</span>
						<Icon name="next" />
					</a>
				</li>
			{/each}
		</ul>
	</section>
{/if}

<style>
	h2 {
		margin-bottom: 10px;
	}

	ul {
		display: grid;
		gap: 10px;
	}

	li {
		max-width: 720px;
	}

	h3 {
		display: flex;
		gap: 9px;
	}

	h3 :global(svg) {
		margin-top: 1px;
	}

	.why {
		margin-top: 6px;
		overflow-wrap: anywhere;
	}

	.sub {
		margin-top: 4px;
	}

	.acts {
		margin-top: 14px;
	}

	.quiet {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 6px 16px;
	}

	.quiet > span {
		flex: 1;
	}

	.quiet b {
		font-weight: 600;
	}

	.quiet .sub {
		display: block;
		margin: 0;
	}

	i {
		flex: none;
		width: 10px;
		height: 10px;
		margin: 4px;
		background: var(--warn);
		transform: rotate(45deg);
	}

	@media (max-width: 820px) {
		.acts :global(.btn) {
			flex: 1 1 auto;
		}
	}
</style>

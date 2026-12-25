<!--
	Something over the screen: in the middle of a wide window, up from the bottom of a phone,
	where pulling it down puts it away.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { cubicOut } from 'svelte/easing';
	import { reduced } from '#lib/motion/reduced.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import { width } from '#lib/ui/width.svelte.ts';
	import { modal } from './modal.ts';

	let {
		title,
		close,
		children,
		foot
	}: {
		title: string;
		close: () => void;
		children: Snippet;
		/** stays in view below whatever scrolls */
		foot?: Snippet;
	} = $props();

	const EASE = 'cubic-bezier(0.32, 0.72, 0, 1)';
	/** pulled down this far, or flicked, it goes */
	const FAR = 110;
	const FLICK = 0.5;

	let el: HTMLElement;
	const took = () => (reduced() ? 0 : width.phone ? 220 : 130);

	const fade = (_: Element) => ({ duration: took(), css: (t: number) => `opacity: ${t}` });

	/** it goes back the way it came, from wherever a finger left it, whoever puts it away */
	function leave(_: Element) {
		return width.phone
			? {
					duration: took(),
					easing: cubicOut,
					css: (_: number, gone: number) =>
						`transform: translateY(calc(${pulled}px + ${gone} * (100% - ${pulled}px)))`
				}
			: {
					duration: took(),
					css: (t: number, gone: number) => `opacity: ${t}; transform: scale(${1 - gone * 0.02})`
				};
	}

	const open = (dialog: HTMLDialogElement) => {
		const left = modal(close)(dialog);
		// or the button that closes it would have the focus, and its ring
		dialog.querySelector('h2')?.focus();
		// the page under it must not scroll along with a finger on the sheet
		document.documentElement.style.overflow = 'hidden';
		return () => {
			left();
			document.documentElement.style.overflow = '';
		};
	};

	let start: { y: number; at: number } | null = null;
	let pulled = 0;
	function down(e: PointerEvent) {
		if (!width.phone || (e.target as Element).closest('button')) return;
		(e.currentTarget as Element).setPointerCapture(e.pointerId);
		start = { y: e.clientY, at: performance.now() };
	}
	function move(e: PointerEvent) {
		if (!start) return;
		pulled = Math.max(0, e.clientY - start.y);
		el.style.transform = `translateY(${pulled}px)`;
	}
	function up() {
		if (!start) return;
		const speed = pulled / (performance.now() - start.at);
		start = null;
		if (pulled > FAR || (pulled > 20 && speed > FLICK)) return close();
		el.animate([{ transform: `translateY(${pulled}px)` }, { transform: 'none' }], {
			duration: 200,
			easing: EASE
		});
		el.style.transform = '';
		pulled = 0;
	}
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions, a11y_no_static_element_interactions -->
<dialog
	aria-label={title}
	{@attach open}
	oncancel={(e) => (e.preventDefault(), close())}
	onclick={(e) => !el.contains(e.target as Node) && close()}
>
	<div class="scrim" out:fade|global></div>
	<div class="sheet" bind:this={el} out:leave|global>
		<header onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}>
			<h2 tabindex="-1">{title}</h2>
			<button class="ib" onclick={() => close()} aria-label="close"><Icon name="close" /></button>
		</header>
		<div class="body">{@render children()}</div>
		{#if foot}<footer>{@render foot()}</footer>{/if}
	</div>
</dialog>

<style>
	dialog {
		display: grid;
		place-items: center;
		width: 100%;
		height: 100%;
		background: none;
		overflow: hidden;
	}

	dialog::backdrop {
		background: none;
	}

	.scrim {
		position: absolute;
		inset: 0;
		background: var(--scrim);
		animation: appear var(--t2) var(--e);
	}

	.sheet {
		position: relative;
		display: flex;
		flex-direction: column;
		width: min(560px, calc(100vw - 48px));
		max-height: min(760px, calc(100dvh - 64px));
		border-radius: var(--r3);
		background: var(--panel);
		box-shadow: var(--lift);
		overflow: hidden;
		animation: rise var(--t2) var(--e);
	}

	header {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 14px 14px 6px 24px;
	}

	h2 {
		font-size: var(--s5);
		outline: none;
	}

	.body {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: 8px 24px 24px;
	}

	footer {
		padding: 14px 24px 20px;
		border-top: 1px solid var(--rule);
	}

	@keyframes appear {
		from {
			opacity: 0;
		}
	}

	@keyframes rise {
		from {
			opacity: 0;
			transform: scale(0.98);
		}
	}

	@media (max-width: 820px) {
		dialog {
			place-items: end;
		}

		.sheet {
			width: 100%;
			max-height: calc(100dvh - 48px);
			border-radius: var(--r3) var(--r3) 0 0;
			animation: up 320ms cubic-bezier(0.32, 0.72, 0, 1);
		}

		header {
			padding: 12px 8px 4px var(--pad);
			touch-action: none;
		}

		.body {
			padding: 8px var(--pad) calc(20px + var(--safe));
		}

		.body:not(:last-child) {
			padding-bottom: 20px;
		}

		footer {
			padding: 12px var(--pad) calc(12px + var(--safe));
		}

		@keyframes up {
			from {
				transform: translateY(100%);
			}
		}
	}
</style>

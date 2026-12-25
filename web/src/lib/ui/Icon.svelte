<script lang="ts" module>
	const PATHS = {
		back: 'M12.5 4.5L7 10l5.5 5.5',
		next: 'M8 5l5 5-5 5',
		up: 'M5 12.5L10 7l5 5.5',
		down: 'M5 7.5L10 13l5-5.5',
		search: 'M14 9A5 5 0 1 1 4 9a5 5 0 0 1 10 0zM13 13l4 4',
		lanes: 'M3 5.5h8M6 10h10M3 14.5h6',
		knob: 'M16.6 10a6.6 6.6 0 1 1-13.2 0 6.6 6.6 0 0 1 13.2 0zM10 10V5.4',
		close: 'M5.5 5.5l9 9m0-9l-9 9',
		end: 'M10 3.5v10M5.5 9.5L10 14l4.5-4.5M5 17h10',
		out: 'M7 4h9v9M16 4L5 15'
	};
	export type IconName = keyof typeof PATHS;
</script>

<script lang="ts">
	let { name, size = 20 }: { name: IconName; size?: number } = $props();
</script>

<svg viewBox="0 0 20 20" width={size} height={size} aria-hidden="true">
	<path d={PATHS[name]} />
</svg>

<style>
	svg {
		flex: none;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.6;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
</style>

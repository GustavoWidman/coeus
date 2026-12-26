/**
 * The browser's say in whether a page may ask an address on the tailnet. A headless browser
 * never shows the prompt and reports it as open, so tests answer for the person who refused.
 *
 * Playwright sends `stubAccess` as source, so it uses nothing from outside its body. The page
 * answers anew through `setAccess`.
 */

declare global {
	var setAccess: (state: PermissionState) => void;
}

export function stubAccess(first: PermissionState) {
	const status = Object.assign(new EventTarget(), {
		name: 'local-network-access',
		state: first,
		onchange: null as (() => void) | null
	});
	globalThis.setAccess = (state) => {
		status.state = state;
		status.onchange?.();
	};
	const query = navigator.permissions.query.bind(navigator.permissions);
	navigator.permissions.query = async (asked: PermissionDescriptor) =>
		(asked.name as string) === status.name ? (status as unknown as PermissionStatus) : query(asked);
}

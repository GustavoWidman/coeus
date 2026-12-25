/**
 * Opens a dialog over the page it is in. The way back puts it away with the page under it, and
 * what had the focus before has it again after.
 */
export const modal = (close: () => void) => (dialog: HTMLDialogElement) => {
	const opener = document.activeElement;
	dialog.showModal();
	addEventListener('popstate', close);
	return () => {
		removeEventListener('popstate', close);
		if (opener instanceof HTMLElement && opener.isConnected) opener.focus({ preventScroll: true });
	};
};

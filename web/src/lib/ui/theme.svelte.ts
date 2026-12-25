/** The appearance chosen on this device, or the system's. `static/theme.js` sets it at launch. */
export type Theme = 'system' | 'light' | 'dark';

const saved = () => {
	try {
		const theme = localStorage.getItem('theme');
		return theme === 'light' || theme === 'dark' ? theme : 'system';
	} catch {
		return 'system';
	}
};

let theme = $state<Theme>(saved());

const COLORS = { light: '#f6f6f3', dark: '#0b0b0c' };

export const appearance = {
	get theme() {
		return theme;
	},
	set theme(next: Theme) {
		theme = next;
		const root = document.documentElement;
		if (next === 'system') delete root.dataset.theme;
		else root.dataset.theme = next;
		for (const meta of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')) {
			const own = meta.media.includes('dark') ? COLORS.dark : COLORS.light;
			meta.content = next === 'system' ? own : COLORS[next];
		}
		try {
			if (next === 'system') localStorage.removeItem('theme');
			else localStorage.setItem('theme', next);
		} catch {}
	}
};

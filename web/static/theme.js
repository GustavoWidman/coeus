// Runs before anything is drawn, so an appearance chosen on this device never flashes the other
// one. It is a file of its own because the page's policy runs no inline script.
try {
	const theme = localStorage.getItem('theme');
	if (theme === 'light' || theme === 'dark') {
		document.documentElement.dataset.theme = theme;
		for (const meta of document.querySelectorAll('meta[name="theme-color"]'))
			meta.content = theme === 'light' ? '#f6f6f3' : '#0b0b0c';
	}
} catch {}

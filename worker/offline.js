const PERIOD = 15000;
const hand = document.getElementById('hand');
const asked = document.getElementById('asked');
const still = matchMedia('(prefers-reduced-motion: reduce)');
let at = Date.now();
let timer = 0;
let asking = false;

// the look picked in the app, which keeps it under this name
try {
	const theme = localStorage.getItem('theme');
	if (theme) document.documentElement.dataset.theme = theme;
} catch {}

// Asks for this same page again, and reloads once the answer no longer comes from the offline
// Worker. A hidden tab waits, and asks as soon as it is shown.
async function ask() {
	if (asking || document.hidden) return;
	asking = true;
	clearTimeout(timer);
	try {
		const res = await fetch(location.href, {
			method: 'HEAD',
			cache: 'no-store'
		});
		if (res.ok && !res.headers.has('coeus-offline')) return location.reload();
	} catch {}
	asking = false;
	at = Date.now();
	tell();
	wait();
}

function wait() {
	timer = setTimeout(ask, PERIOD);
	if (still.matches) return;
	hand.animate([{ transform: 'rotate(0)' }, { transform: 'rotate(1turn)' }], PERIOD);
}

function tell() {
	const s = Math.round((Date.now() - at) / 1000);
	const text = s < 2 ? 'asked just now' : `asked ${s} seconds ago`;
	// writing the same words again would still repaint them
	if (asked.textContent !== text) asked.textContent = text;
}

document.getElementById('copy').addEventListener('click', async (e) => {
	const button = e.currentTarget;
	try {
		await navigator.clipboard.writeText(document.getElementById('cmd').textContent);
		button.textContent = 'copied';
		setTimeout(() => (button.textContent = 'copy'), 1500);
	} catch {}
});
document.addEventListener('visibilitychange', ask);
addEventListener('online', ask);
setInterval(tell, 1000);
wait();

/**
 * The one clock the screens read: it moves once a second, and not at all while the page is
 * hidden or what is on screen may be old, so nothing on it seems to go on that nobody has heard
 * of since. It is the server's, since every time the server sends is, and a device's own can be
 * minutes off.
 */

/** less than this is the time the answer took to come, not a clock that is wrong */
const CLOSE = 2000;

let ahead = 0;
let ms = $state(Date.now());
let timer: ReturnType<typeof setInterval> | undefined;
let still = false;

function read() {
	if (!still) ms = Date.now() + ahead;
}

function start() {
	clearInterval(timer);
	read();
	if (!document.hidden) timer = setInterval(read, 1000);
}

document.addEventListener('visibilitychange', start);
start();

export const now = {
	get ms() {
		return ms;
	},
	/** the server says what time it is */
	tell(server: number) {
		const off = server - Date.now();
		ahead = Math.abs(off) < CLOSE ? 0 : off;
		read();
	},
	/** stands still, where it is or at the moment that what is on screen was true */
	stop(at: number = ms) {
		still = true;
		ms = at;
	},
	go() {
		still = false;
		read();
	}
};

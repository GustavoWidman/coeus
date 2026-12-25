/** Names set along a ring. */
import { arc } from './geometry.ts';

/** how wide a character of the ring's type is on average, in the drawing's units */
const WIDE = 7.7;
/** the ring a name stands on, and the one it hangs from in the lower half */
const ABOVE = 173.5;
const BELOW = 184;

export interface Name {
	text: string;
	d: string;
}

/** `text` centred at the angle `mid`, cut to what `half` degrees to each side hold */
export function along(text: string, mid: number, half: number): Name | null {
	const turn = ((mid % 360) + 360) % 360;
	const under = turn > 90 && turn < 270;
	const r = under ? BELOW : ABOVE;
	const reach = Math.min(half, 80);
	const fits = Math.floor((((reach * 2 * Math.PI) / 180) * r) / WIDE);
	if (text.length > fits && fits < 4) return null;
	return {
		text: text.length > fits ? `${text.slice(0, fits - 1)}…` : text,
		d: arc(r, turn - reach, turn + reach, under)
	};
}

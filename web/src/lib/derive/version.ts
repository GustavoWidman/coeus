/** Two versions side by side: what they share at the front, and where each goes its own way. */
export function versions(before: readonly string[], after: readonly string[]) {
	const [from, to] = [before.join(', '), after.join(', ')];
	if (before.length !== 1 || after.length !== 1) return { same: '', from, to };
	let i = 0;
	while (i < from.length && from[i] === to[i]) i++;
	// a number is told apart whole: 1.8 and 1.12 share `1.`, 12 and 13 share nothing
	while (i > 0 && /[0-9A-Za-z]/.test(from[i - 1])) i--;
	return { same: from.slice(0, i), from: from.slice(i), to: to.slice(i) };
}

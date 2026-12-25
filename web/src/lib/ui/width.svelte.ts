/** Whether the screens are laid out for a phone; the stylesheets break at the same width. */
const query = matchMedia('(max-width: 820px)');
let narrow = $state(query.matches);
query.addEventListener('change', (e) => (narrow = e.matches));

export const width = {
	get phone() {
		return narrow;
	}
};

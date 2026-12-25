import { expect, test } from 'vitest';
import { versions } from './version.ts';

test.each([
	[['1.8.0'], ['1.9.2'], { same: '1.', from: '8.0', to: '9.2' }],
	[['12'], ['13'], { same: '', from: '12', to: '13' }],
	[['0.4.2'], ['0.4.2-fixed'], { same: '0.4.', from: '2', to: '2-fixed' }],
	[['1.0', '2.0'], ['2.0'], { same: '', from: '1.0, 2.0', to: '2.0' }]
])('%o to %o', (before, after, want) => expect(versions(before, after)).toEqual(want));

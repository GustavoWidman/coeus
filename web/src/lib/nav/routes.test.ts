import { expect, test } from 'vitest';
import { href, parent, parse, tab, type Route } from './routes.ts';

test.each([
	[{ screen: 'fleet' }, '/'],
	[{ screen: 'deployments' }, '/deployments'],
	[{ screen: 'deployment', order: '2d2eef4459f7ebbf' }, '/deployments/2d2eef4459f7ebbf'],
	[{ screen: 'machine', host: 'oracle 1/2' }, '/machines/oracle%201%2F2'],
	[{ screen: 'job', host: 'lab', job: 58 }, '/machines/lab/jobs/58'],
	[{ screen: 'job', host: 'lab', job: 58, line: 230 }, '/machines/lab/jobs/58#L231'],
	[{ screen: 'settings' }, '/settings'],
	[{ screen: 'signin' }, '/signin']
] as [Route, string][])('%o is %s, both ways', (route, path) => {
	expect(href(route)).toBe(path);
	expect(parse(path)).toEqual(route);
});

test.each([
	['/machines/lab/', { screen: 'machine', host: 'lab' }],
	['/deployments?kind=previews', { screen: 'deployments' }],
	['/device', { screen: 'settings' }],
	['/machines/%E0%A4%A', null],
	['/machines/lab/jobs/last', null],
	['/nowhere', null]
])('%s', (path, route) => expect(parse(path)).toEqual(route));

test('every screen below another leads up to a tab', () => {
	const job: Route = { screen: 'job', host: 'lab', job: 58 };
	expect(parent(job)).toEqual({ screen: 'machine', host: 'lab' });
	expect(parent(parent(job)!)).toEqual({ screen: 'fleet' });
	expect(parent({ screen: 'deployment', order: 'x' })).toEqual({ screen: 'deployments' });
	expect(tab(job)).toBe('fleet');
	expect(parent({ screen: 'settings' })).toBeNull();
});

import { readFileSync } from 'node:fs';
import { describe, expect, test } from 'vitest';
import { ParseError } from './parse.ts';
import {
	parseDeployment,
	parseDeployments,
	parseDiff,
	parseGenerations,
	parseJobs,
	parseLogEvent,
	parseLogPage,
	parseReply
} from './parse-more.ts';

const contract = JSON.parse(
	readFileSync(new URL('../../../../contract/web.json', import.meta.url), 'utf8')
) as any;

/** a log line as the app holds it, with what the server left out filled in */
const whole = (value: any): any =>
	value.lines instanceof Array
		? { ...value, lines: value.lines.map((l: any) => ({ from: null, detail: false, ...l })) }
		: value;

test.each([
	['a page of a log', parseLogPage, contract.page],
	['a diff', parseDiff, contract.diff],
	['a page of deployments', parseDeployments, contract.past.deployments],
	['a deployment', parseDeployment, contract.past.deployment],
	['a page of jobs', parseJobs, contract.past.jobs],
	['generations', parseGenerations, contract.past.generations],
	['the answer to an order', parseReply, contract.control.reply]
])('reads %s of the contract whole', (_, parse, value) => {
	expect(parse(JSON.stringify(value))).toEqual(whole(value));
});

describe('parseLogEvent', () => {
	test.each<[string, unknown]>(contract.log.map((e: any) => [e.kind, e]))(
		'reads the contract %s whole',
		(_, event) => {
			expect(parseLogEvent(JSON.stringify(event))).toEqual(whole(event));
		}
	);

	test('refuses a line of a kind it does not know', () => {
		const lines = structuredClone(contract.log.find((e: any) => e.kind === 'lines'));
		lines.lines[0].kind = 'shout';
		expect(() => parseLogEvent(JSON.stringify(lines))).toThrow(ParseError);
	});
});

test('refuses versions that are not a list', () => {
	const diff = structuredClone(contract.diff);
	diff.changes[0].before = '1.0';
	expect(() => parseDiff(JSON.stringify(diff))).toThrow(ParseError);
});

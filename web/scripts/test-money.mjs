// Money (src/app/money.ts): how many decimals a currency has, whatever Intl's
// data says; amounts by locale, from the minor unit and the code; and what a
// person types, read into minor units without rounding or guessing.
//
//   node scripts/test-money.mjs

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { decimals, money, plain, typed } from '../src/app/money.ts';

let passed = 0;
function test(name, run) {
    try {
        run();
        passed++;
    } catch (e) {
        console.error(`FAIL  ${name}\n${e.stack ?? e}`);
        process.exitCode = 1;
    }
}
// Intl puts no-break spaces and direction marks round the sign; the words are what is compared.
const bare = (s) => s.replace(/[\s\u00a0\u202f]/g, ' ').replace(/[\u200e\u200f]/g, '');

test('a currency has none, two or three decimals, whatever Intl writes it with', () => {
    for (const c of ['JPY', 'KRW', 'CLP', 'XAF', 'MGA', 'ISK', 'UGX', 'jpy']) assert.equal(decimals(c), 0, c);
    for (const c of ['KWD', 'BHD', 'TND', 'IQD', 'LYD', 'JOD', 'OMR']) assert.equal(decimals(c), 3, c);
    for (const c of ['EUR', 'USD', 'RUB', 'HUF', 'PKR', 'IDR', 'TWD', 'ZZZ']) assert.equal(decimals(c), 2, c);
});

test("the server counts each currency the same way, or a price typed here would be charged as another amount", () => {
    const rs = readFileSync(new URL('../../crates/una-core/src/money.rs', import.meta.url), 'utf8');
    const body = rs.slice(rs.indexOf('fn decimals('), rs.indexOf('fn separators('));
    const arms = [...body.matchAll(/((?:"[A-Z]{3}"[\s|]*)+)=> (\d)/g)].map((m) => [Number(m[2]), m[1].match(/[A-Z]{3}/g)]);
    assert.deepEqual(arms.map(([n]) => n), [0, 3]);
    for (const [n, codes] of arms) for (const c of codes) assert.equal(decimals(c), n, c);
    const known = new Set(arms.flatMap(([, codes]) => codes));
    for (const c of Intl.supportedValuesOf('currency')) if (!known.has(c)) assert.equal(decimals(c), 2, c);
});

test('an amount is shown by locale, from the minor unit and the code', () => {
    assert.equal(bare(money(999, 'EUR', 'en')), '€9.99');
    assert.equal(bare(money(999, 'EUR', 'de')), '9,99 €');
    assert.equal(bare(money(149900, 'RUB', 'ru')), '1 499,00 ₽');
    assert.equal(bare(money(500, 'JPY', 'en')), '¥500');
    assert.equal(bare(money(1250, 'KWD', 'en')), 'KWD 1.250');
    assert.equal(bare(money(150000, 'HUF', 'en')), 'HUF 1,500.00', 'not 150,000');
    assert.equal(bare(money(500, 'ISK', 'en')), 'ISK 500', 'counted whole: only what goes to Stripe is in hundredths');
    assert.equal(bare(money(5, 'EUR', 'en')), '€0.05');
    assert.equal(bare(money(9999999999, 'EUR', 'en')), '€99,999,999.99');
    assert.equal(money(999, 'not a code', 'en'), '9.99 not a code', 'never nothing');
});

test('an amount to edit reads back as itself', () => {
    const all = { EUR: [1, 5, 99, 999, 9999999999], JPY: [1, 5, 999, 9999999999], KWD: [10, 1250, 1000000], ISK: [1, 500] };
    for (const [c, amounts] of Object.entries(all)) for (const a of amounts) assert.deepEqual(typed(plain(a, c), c), { amount: a }, `${a} ${c}`);
    assert.equal(plain(5, 'KWD'), '0.005');
    assert.equal(plain(5, 'JPY'), '5');
});

test('what is typed becomes minor units, a comma or a point', () => {
    assert.deepEqual(typed('9.99', 'EUR'), { amount: 999 });
    assert.deepEqual(typed('9,99', 'EUR'), { amount: 999 });
    assert.deepEqual(typed(' 1 499,5 ', 'RUB'), { amount: 149950 });
    assert.deepEqual(typed('10', 'EUR'), { amount: 1000 });
    assert.deepEqual(typed('10', 'JPY'), { amount: 10 });
    assert.deepEqual(typed('1.25', 'KWD'), { amount: 1250 });
    assert.deepEqual(typed('1.250', 'KWD'), { amount: 1250 }, 'three decimals are how KWD is written');
    assert.deepEqual(typed('500', 'ISK'), { amount: 500 });
    assert.deepEqual(typed('4.35', 'EUR'), { amount: 435 }, 'no float in between');
    assert.deepEqual(typed('1.10', 'EUR'), { amount: 110 });
});

test('what would be guessed at, rounded or out of range is refused', () => {
    for (const s of ['1,000', '1.000', '12.500', '1,000.50']) assert.equal(typed(s, 'EUR').error, 'ambiguous', s);
    assert.equal(typed('1.000', 'JPY').error, 'ambiguous');
    assert.equal(typed('1.000.000', 'KWD').error, 'ambiguous');
    assert.equal(typed('9.999', 'EUR').error, 'ambiguous');
    assert.equal(typed('0.999', 'EUR').error, 'decimals');
    for (const c of ['JPY', 'ISK', 'UGX']) assert.equal(typed('9.5', c).error, 'whole', c);
    assert.equal(typed('1.255', 'KWD').error, 'last_zero');
    assert.equal(typed('1.2555', 'KWD').error, 'decimals');
    for (const s of ['', '-5', '€5', '5e3', 'abc', '.5', '5.', 'NaN']) assert.equal(typed(s, 'EUR').error, 'number', s);
    for (const s of ['0', '0.00', '100000000', '99999999999999999999']) assert.equal(typed(s, 'EUR').error, 'range', s);
});

if (!process.exitCode) console.log(`money: ${passed} passed`);

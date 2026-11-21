// Studio's small rules, run as they are (type stripping):
//
// - src/studio/numbers.ts reads a decimal comma and refuses what isn't a
//   number, so `1,5` or `abc` never goes out as NaN (JSON `null`, which
//   una-rs reads as no limit), and refuses `1,000` as ambiguous rather than
//   read it as 1.
// - src/app/studio-access.ts opens Studio to whoever an area's routes let
//   in: a Studio permission, or a member permission such as
//   `admin.assign_roles` that Accounts' routes accept; not to a member
//   holding neither.
//
//   node scripts/test-studio.mjs

import { registerHooks } from 'node:module';

// The sources import each other without an extension, as Vite resolves them.
registerHooks({
    resolve(specifier, context, next) {
        if (/^\.\.?\//.test(specifier) && !/\.[cm]?[jt]sx?$/.test(specifier)) {
            try {
                return next(`${specifier}.ts`, context);
            } catch {
                // Not a .ts file: as it is.
            }
        }
        return next(specifier, context);
    },
});

const { parseNumber, parseOptional } = await import('../src/studio/numbers.ts');
const { canOpenStudio } = await import('../src/app/studio-access.ts');

let failed = 0;
function expect(name, ok, observed) {
    if (!ok) failed += 1;
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${ok ? '' : `: ${JSON.stringify(observed)}`}`);
}

expect('1,5 is one and a half', parseNumber('1,5').value === 1.5, parseNumber('1,5'));
expect('1.5 is one and a half', parseNumber('1.5').value === 1.5, parseNumber('1.5'));
expect('10 000 is ten thousand', parseNumber('10 000').value === 10000, parseNumber('10 000'));
for (const raw of ['abc', '1,5,0', '1e3', '0x10', 'Infinity', '', '1,000.5']) {
    const r = parseNumber(raw);
    expect(`${JSON.stringify(raw)} is no number`, r.error !== undefined && r.value === undefined, r);
}
// A comma or a point before three digits is thousands in one language and a
// fraction in another: refused, never read as 1 or 10 for 1000 or 10000.
for (const raw of ['1,000', '10,000', '100,000', '1,000,000', '-1,000', '1,000.5', '1.000', '10.000', '1.000.000', '-1.000', '1.000,5', '1.500']) {
    const r = parseNumber(raw);
    expect(`${JSON.stringify(raw)} is ambiguous`, r.error === 'web.studio.settings.ambiguous_number' && r.value === undefined, r);
}
// A whole number has no fraction to write: any point or comma is refused.
for (const raw of ['1,000', '1.000', '10.000', '1,0000', '01,000', '1.0', '1,5', '10,000']) {
    const r = parseNumber(raw, { integer: true });
    expect(`a whole number refuses ${JSON.stringify(raw)}`, r.error === 'web.studio.settings.whole_number' && r.value === undefined, r);
}
expect('an optional whole number refuses 10.000', parseOptional('10.000', { integer: true }).error === 'web.studio.settings.whole_number', parseOptional('10.000', { integer: true }));
expect('an optional whole number refuses 10,000', parseOptional('10,000', { integer: true }).error === 'web.studio.settings.whole_number', parseOptional('10,000', { integer: true }));
expect('10 000 is a whole ten thousand', parseNumber('10 000', { integer: true }).value === 10000, parseNumber('10 000', { integer: true }));
expect('0.500 is a half', parseNumber('0.500').value === 0.5, parseNumber('0.500'));
expect('1.25 is one and a quarter', parseNumber('1.25').value === 1.25, parseNumber('1.25'));
expect('0,500 is a half', parseNumber('0,500').value === 0.5, parseNumber('0,500'));
expect('1,25 is one and a quarter', parseNumber('1,25').value === 1.25, parseNumber('1,25'));
expect('1,2345 is a fraction', parseNumber('1,2345').value === 1.2345, parseNumber('1,2345'));
expect('1 000,5 is a decimal comma after a space between thousands', parseNumber('1 000,5').value === 1000.5, parseNumber('1 000,5'));
expect('1000 is a thousand', parseNumber('1000', { integer: true }).value === 1000, parseNumber('1000', { integer: true }));
expect('a whole number refuses 1,5', parseNumber('1,5', { integer: true }).error === 'web.studio.settings.whole_number', parseNumber('1,5', { integer: true }));
expect('a count of at least 1 refuses 0', parseNumber('0', { integer: true, min: 1 }).error === 'problem.out_of_range', parseNumber('0', { integer: true, min: 1 }));
expect('a limit refuses -2', parseNumber('-2', { min: 0 }).error === 'problem.out_of_range', parseNumber('-2', { min: 0 }));
expect('an empty optional field is null', parseOptional('  ').value === null, parseOptional('  '));
expect('an optional field still refuses abc', parseOptional('abc').error !== undefined, parseOptional('abc'));

const me = (permissions) => ({ permissions, studio_roles: [] });
expect('a Studio permission opens Studio', canOpenStudio(me(['posts.create', 'studio.content'])), null);
expect('admin.assign_roles alone opens Studio (Accounts)', canOpenStudio(me(['posts.create', 'admin.assign_roles'])), null);
expect('social.moderate alone opens Studio (home)', canOpenStudio(me(['social.moderate'])), null);
expect('a plain member gets no Studio', !canOpenStudio(me(['posts.create', 'comments.create'])), null);
expect('a guest gets no Studio', !canOpenStudio(null), null);

if (failed > 0) process.exit(1);

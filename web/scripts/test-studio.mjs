// Studio's small rules, run as they are (type stripping):
//
// - src/studio/numbers.ts reads a decimal comma and refuses what isn't a
//   number, so `1,5` or `abc` never goes out as NaN (JSON `null`, which
//   una-rs reads as no limit).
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

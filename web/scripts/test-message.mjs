// The app's message renderer (src/app/message.ts) over the cases the server
// and una-rs-client both pass (neo/packages/una-rs-client/test/message-cases.json,
// read by path). Node runs the TypeScript file as it is (type stripping).
//
//   node scripts/test-message.mjs

import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const { formatMessage } = await import('../src/app/message.ts');
const cases = JSON.parse(
    readFileSync(fileURLToPath(new URL('../../neo/packages/una-rs-client/test/message-cases.json', import.meta.url)), 'utf8'),
);

let failed = 0;
for (const c of cases.render) {
    const got = formatMessage(c.message, c.args, c.language ?? undefined);
    if (got !== c.text) {
        failed += 1;
        console.error(`FAIL ${JSON.stringify(c.message)} ${JSON.stringify(c.args)} in ${c.language}: got ${JSON.stringify(got)}, want ${JSON.stringify(c.text)}`);
    }
}
console.log(`${cases.render.length - failed} of ${cases.render.length} render cases pass`);
if (failed > 0) process.exit(1);

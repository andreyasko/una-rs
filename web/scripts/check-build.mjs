// Fails when the build's una-web.json doesn't allow exactly the inline
// scripts its index.html runs.
//
// una-rs answers every page with `script-src 'self'` plus the hashes in
// una-web.json (crates/una-web), so an inline script whose hash is missing
// is blocked in the browser, with nothing failing on the server. This
// reads dist/index.html as it was written, hashes each inline script
// that runs (not `src=` files, not `type="application/json"` data) and
// compares. Run after `npm run build`.

import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';

const dist = process.argv[2] ?? fileURLToPath(new URL('../dist/', import.meta.url));
let html;
let manifest;
try {
    html = readFileSync(join(dist, 'index.html'), 'utf8');
    manifest = JSON.parse(readFileSync(join(dist, 'una-web.json'), 'utf8'));
} catch (e) {
    console.error(`No build to check (${e.message}): run npm run build first.`);
    process.exit(2);
}

const inline = [];
for (const m of html.matchAll(/<script(\s[^>]*)?>([\s\S]*?)<\/script>/gi)) {
    const attributes = m[1] ?? '';
    if (/\ssrc=/i.test(attributes) || /type=["']?application\/json/i.test(attributes)) continue;
    inline.push('sha256-' + createHash('sha256').update(m[2]).digest('base64'));
}
const listed = new Set(manifest.script_hashes ?? []);
const missing = inline.filter((hash) => !listed.has(hash));
const extra = [...listed].filter((hash) => !inline.includes(hash));
if (missing.length > 0 || extra.length > 0) {
    if (missing.length > 0) console.error(`Inline scripts una-web.json doesn't allow: ${missing.join(', ')}`);
    if (extra.length > 0) console.error(`Hashes in una-web.json no inline script has: ${[...extra].join(', ')}`);
    console.error('The CSP would block them: see the una-manifest plugin in vite.config.ts.');
    process.exit(1);
}
console.log(`${inline.length} inline script(s), each allowed by its hash in una-web.json`);

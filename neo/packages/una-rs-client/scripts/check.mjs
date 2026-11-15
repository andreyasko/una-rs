// Fails when the generated sources or the package's version aren't what
// una-rs's OpenAPI document gives: someone edited a generated file, or the
// API changed and nobody ran `generate`. Writes nothing.
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { loadDocument, readManifest, render, root, run, Stop } from './generated.mjs';

/** The first line that differs, 1-based, for the message. */
function firstDifference(a, b) {
    const x = a.split('\n');
    const y = b.split('\n');
    const i = x.findIndex((line, n) => line !== y[n]);
    return (i === -1 ? Math.min(x.length, y.length) : i) + 1;
}

run(async () => {
    const document = await loadDocument();
    const { files, version, summary } = await render(document);

    const stale = [];
    for (const [path, text] of Object.entries(files)) {
        const file = join(root, path);
        if (!existsSync(file)) stale.push(`${path}: missing`);
        else {
            const current = readFileSync(file, 'utf8');
            if (current !== text) stale.push(`${path}: differs from line ${firstDifference(current, text)}`);
        }
    }
    const manifest = readManifest();
    if (manifest.version !== version) stale.push(`package.json: version ${manifest.version}, the document's is ${version}`);

    if (stale.length > 0) {
        throw new Stop(
            `not what ${document.shown} gives:\n  ${stale.join('\n  ')}\n` +
                'Run `yarn workspace una-rs-client generate` and commit the result; never edit the generated files.',
        );
    }
    console.log(`una-rs-client: up to date with ${document.shown}: ${summary}`);
});

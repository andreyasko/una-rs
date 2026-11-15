// Writes src/schema.ts and src/blocks.ts from una-rs's OpenAPI document and
// sets the package's version to the document's (scripts/generated.mjs says
// where the document comes from).
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { loadDocument, readManifest, render, root, run } from './generated.mjs';

run(async () => {
    const document = await loadDocument();
    const { files, version, summary } = await render(document);
    for (const [path, text] of Object.entries(files)) writeFileSync(join(root, path), text);

    const manifest = readManifest();
    if (manifest.version !== version) {
        manifest.version = version;
        writeFileSync(join(root, 'package.json'), `${JSON.stringify(manifest, null, 2)}\n`);
    }
    console.log(`una-rs-client: generated from ${document.shown}: ${summary}`);
});

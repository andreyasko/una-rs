// What `generate` writes and `check` compares: src/schema.ts and src/blocks.ts
// from the API's OpenAPI document, and the package's version, which is the
// document's `info.version` so a client says which API it was made from.
import { existsSync, readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import openapiTS, { astToString, COMMENT_HEADER } from 'openapi-typescript';
import { blocks } from './blocks.mjs';

export const root = join(import.meta.dirname, '..');

/** The repository's document, when the package sits in una-rs at neo/packages/una-rs-client. */
const REPOSITORY_DOCUMENT = join(root, '../../../openapi.json');

const SEMVER = /^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$/;

/** A problem the person running the script can fix; printed without a stack. */
export class Stop extends Error {}

/** Runs a script's `main`, printing a `Stop` as a plain message. */
export function run(main) {
    main().catch((e) => {
        console.error(e instanceof Stop ? `una-rs-client: ${e.message}` : e);
        process.exit(1);
    });
}

/**
 * The document: `UNA_RS_OPENAPI` (a file, relative to the working directory,
 * or an http(s) URL of a running server's /api/v1/openapi.json), else the
 * repository's openapi.json.
 */
export async function loadDocument() {
    const env = process.env.UNA_RS_OPENAPI;
    const url = env && /^https?:\/\//i.test(env);
    const source = url ? env : resolve(env || REPOSITORY_DOCUMENT);
    const shown = url ? env : relative(process.cwd(), source) || source;

    let text;
    if (url) {
        let res;
        try {
            res = await fetch(env);
        } catch (e) {
            throw new Stop(`can't fetch ${env}: ${e.cause?.message ?? e.message}`);
        }
        if (!res.ok) throw new Stop(`${env} answered ${res.status}`);
        text = await res.text();
    } else if (existsSync(source)) {
        text = readFileSync(source, 'utf8');
    } else if (env) {
        throw new Stop(`UNA_RS_OPENAPI names ${source}, which doesn't exist`);
    } else {
        throw new Stop(
            `no OpenAPI document at ${source}. Outside the una-rs repository, set UNA_RS_OPENAPI ` +
                `to a copy of una-rs's openapi.json or to a server's http(s)://<host>/api/v1/openapi.json.`,
        );
    }

    let doc;
    try {
        doc = JSON.parse(text);
    } catch (e) {
        throw new Stop(`${shown} isn't JSON: ${e.message}`);
    }
    const version = doc?.info?.version;
    if (typeof version !== 'string' || !SEMVER.test(version)) {
        throw new Stop(`${shown} has no semver info.version (found ${JSON.stringify(version)})`);
    }
    return { doc, shown, version };
}

/** Every generated file, by its path in the package, and the package version. */
export async function render({ doc, version }) {
    const schema =
        COMMENT_HEADER +
        astToString(await openapiTS(doc, { emptyObjectsUnknown: true, defaultNonNullable: false }));
    const kinds = blocks(doc);
    return {
        files: { 'src/schema.ts': schema, 'src/blocks.ts': kinds.text },
        version,
        summary: `${kinds.count} block kinds, version ${version}`,
    };
}

export function readManifest() {
    return JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
}

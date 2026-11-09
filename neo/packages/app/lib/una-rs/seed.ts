/**
 * Forms a server-rendered page came with (`seedFromPage` in `./index`), for a
 * form's query to answer from once instead of asking una-rs. They don't go in
 * the query cache directly: the browser's first render must match the
 * server's, which drew the form's place empty.
 */
export const seededForms = new Map<string, unknown>();

export function takeSeededForm(name: string): unknown {
    const doc = seededForms.get(name);
    seededForms.delete(name);
    return doc;
}

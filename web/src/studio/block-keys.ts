/**
 * A page's blocks, as una-rs answers them after a save, under the keys
 * the builder sent them with (pages.tsx), so a key means the same block
 * before and after: its card isn't drawn again and its panel stays open.
 *
 * una-rs doesn't answer the blocks in the order they were sent: it numbers
 * them inside each cell as they came, and answers them by cell and then by
 * that number (una-layout's `write_blocks` and `load_page`). The builder's
 * list is in no such order (Add puts a block last, whatever its cell), so
 * a key goes to its block by the cell and the place in it, never by the
 * place in the whole list, which gave a new block in `main` the key of the
 * block in `side` and opened that one's panel after Save.
 */
export function keysAsSent<B extends { cell: string; key: string }>(sent: readonly { cell: string; key: string }[], stored: readonly B[]): B[] {
    const queues = new Map<string, string[]>();
    for (const b of sent) queues.set(b.cell, [...(queues.get(b.cell) ?? []), b.key]);
    return stored.map((b) => ({ ...b, key: queues.get(b.cell)?.shift() ?? b.key }));
}

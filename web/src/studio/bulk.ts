/**
 * A write for each of the rows picked in a list (Jobs, Moderation): a few at a time, each let finish whatever the
 * others answered, so the list is asked for again only once none is on its way.
 */

/** How many go at once. */
const AT_ONCE = 4;

/**
 * Sends `write` for each of `ids`. Answers the first failure, or null when all went through. A question the person
 * closed (a problem that is `dismissed`: the confirm dialog's Cancel) sends no more, as each would ask it again.
 */
export async function sendEach(ids: readonly string[], write: (id: string) => Promise<unknown>): Promise<{ error: unknown } | null> {
    let failure: { error: unknown } | null = null;
    let stopped = false;
    let at = 0;
    const worker = async () => {
        while (!stopped && at < ids.length) {
            const id = ids[at++]!;
            try {
                await write(id);
            } catch (error) {
                failure ??= { error };
                if ((error as { dismissed?: boolean } | null)?.dismissed) stopped = true;
            }
        }
    };
    await Promise.all(Array.from({ length: Math.min(AT_ONCE, ids.length) }, worker));
    return failure;
}

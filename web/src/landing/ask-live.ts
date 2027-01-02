/**
 * What the form block's forms open to everyone (blocks/form.tsx: asking for
 * an invitation, writing to the site, unsubscribing) do once someone sends one. Apart from the
 * block, as sign-in-live.tsx is, so drawing a page loads none of it.
 */
import { Problem } from '../app/api';
import { fieldText, problemText } from '../app/problems';
import { send } from '../app/send';
import { swap } from '../app/transition';

/** What una-rs refused, in words: each field's own by its name, else what the form says above its button. */
export type Refusal = { words: string; fields: Record<string, string> };

/** Posts `body`; `done` then draws what it came to, as a transition. Answers the refusal, or null when it was sent. */
export async function ask(path: string, body: unknown, done: () => void): Promise<Refusal | null> {
    try {
        await send('POST', path, body);
    } catch (e) {
        const fields = Object.fromEntries((e instanceof Problem ? e.errors : []).map((x) => [x.field, fieldText(e, x.field) ?? '']));
        return { words: Object.keys(fields).length ? '' : problemText(e), fields };
    }
    await swap(done, 'same');
    return null;
}

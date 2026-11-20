/**
 * A post card. una-rs renders the same markup in `spike/solid/server/templates/post.html`;
 * the two are kept equal by hand (see the evaluation in docs/).
 */
import { createSignal, Show } from 'solid-js';
import { Link } from '@tanstack/solid-router';
import type { Activity } from './api';
import { signedIn } from './api';
import { enqueue, pending } from './outbox';

/** What this device did, until the server's answer is read again. */
const [mineOverride, setMineOverride] = createSignal<Record<string, string | null>>({});

export function PostCard(props: { activity: Activity; link?: boolean }) {
    const item = () => props.activity.object as any;
    const id = () => item().id as string;
    const serverMine = () => (item().viewer?.reaction ?? null) as string | null;
    const queued = () => pending().find((w) => w.target === 'reaction:' + id());
    const mine = () => {
        const q = queued();
        if (q) return q.method === 'PUT' ? 'like' : null;
        const o = mineOverride();
        return id() in o ? o[id()] : serverMine();
    };
    const count = () => (item().stats?.reactions ?? 0) + (mine() ? 1 : 0) - (serverMine() ? 1 : 0);
    const toggle = () => {
        const next = mine() ? null : 'like';
        setMineOverride((o) => ({ ...o, [id()]: next }));
        void enqueue({
            method: next ? 'PUT' : 'DELETE',
            path: `/content/${id()}/reaction`,
            body: next ? { kind: next } : undefined,
            target: 'reaction:' + id(),
        });
    };
    return (
        <article class="post" data-id={id()}>
            <header>
                <a href={'/@' + item().author?.handle}>{item().author?.display_name}</a>
                <time datetime={item().published_at}>{new Date(item().published_at).toLocaleString()}</time>
            </header>
            <div class="body" innerHTML={item().card?.body_html ?? ''} />
            <footer>
                <button
                    type="button"
                    class={queued() ? 'pending' : undefined}
                    aria-pressed={mine() ? 'true' : 'false'}
                    disabled={!signedIn()}
                    onClick={toggle}
                >
                    ♥ <span>{count()}</span>
                </button>
                <Show when={props.link}>
                    <Link class="open" to="/posts/$id" params={{ id: id() }}>
                        {item().stats?.comments ?? 0} comments
                    </Link>
                </Show>
            </footer>
        </article>
    );
}

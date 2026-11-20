import { createMemo, For, Loading, Show, createSignal, Errored } from 'solid-js';
import { useNavigate, useParams } from '@tanstack/solid-router';
import { get, send, signedIn, type Activity, type Page, type ResolvedPage } from './api';
import { PostCard } from './card';

/** Errored hands its fallback the error as an accessor. */
export const why = (e: any) => { const v = typeof e === 'function' ? e() : e; return String(v?.message ?? v); };

export function Feed() {
    const page = createMemo(() => get<Page<Activity>>(signedIn() ? '/feeds/home?limit=20' : '/feeds/public?limit=20'));
    return (
        <main>
            <h1>{signedIn() ? 'Home' : 'Public'}</h1>
            <Errored fallback={(e: any) => <p class="error">{why(e)}</p>}>
                <Loading fallback={<p>Loading…</p>}>
                    <For each={page().items}>{(a) => <PostCard activity={a} link />}</For>
                </Loading>
            </Errored>
        </main>
    );
}

export function Post() {
    const params = useParams({ from: '/posts/$id' });
    const activity = createMemo(() => get<Activity>(`/feed-posts/${params().id}`));
    return (
        <main>
            <Errored fallback={(e: any) => <p class="error">{why(e)}</p>}>
                <Loading fallback={<p>Loading…</p>}>
                    <PostCard activity={activity()} />
                </Loading>
            </Errored>
        </main>
    );
}

export function Login() {
    const [error, setError] = createSignal('');
    const navigate = useNavigate();
    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        const f = new FormData(e.currentTarget as HTMLFormElement);
        const res = await send('POST', '/auth/login', { email: f.get('email'), password: f.get('password'), client: 'web' }, crypto.randomUUID());
        if (!res.ok) return setError((await res.json()).code ?? 'failed');
        location.assign('/'); // the session cookie changes what every page answers
        void navigate;
    };
    return (
        <main>
            <h1>Sign in</h1>
            <form class="schema" onSubmit={submit}>
                <label>Email <input type="text" name="email" autocomplete="username" /></label>
                <label>Password <input type="text" name="password" autocomplete="current-password" /></label>
                <button type="submit">Sign in</button>
                <Show when={error()}><p class="error">{error()}</p></Show>
            </form>
        </main>
    );
}

/** Every other path: whatever una-rs's layout says is there. */
export function Resolved() {
    const params = useParams({ strict: false });
    const page = createMemo(() =>
        get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent('/' + ((params() as any)._splat ?? ''))}`),
    );
    return (
        <main>
            <Errored fallback={(e: any) => <p class="error">Not found ({why(e)})</p>}>
                <Loading fallback={<p>Loading…</p>}>
                    <h1>{page().title || page().title_key}</h1>
                    <For each={page().cells}>
                        {(cell) => (
                            <section>
                                <h2>{cell.name}</h2>
                                <ul>
                                    <For each={cell.blocks}>{(b) => <li><code>{b.kind}</code> {b.title || b.title_key}</li>}</For>
                                </ul>
                            </section>
                        )}
                    </For>
                </Loading>
            </Errored>
        </main>
    );
}

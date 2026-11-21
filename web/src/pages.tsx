import { createMemo, Errored, For, Loading } from 'solid-js';
import { useParams } from '@solidjs/router';
import { get, type Branding, type Discovery, type ResolvedPage } from './api';

/** Errored hands its fallback the error, or an accessor of it. */
const why = (e: unknown) => {
    const v = typeof e === 'function' ? (e as () => unknown)() : e;
    return String((v as { message?: unknown } | undefined)?.message ?? v);
};

/** The site's name and the server it runs on. */
export function Home() {
    const branding = createMemo(() => get<Branding>('/branding'));
    const discovery = createMemo(() => get<Discovery>('/system/discovery'));
    return (
        <main>
            <Errored fallback={(e: unknown) => <p class="error">{why(e)}</p>}>
                <Loading fallback={<p>Loading…</p>}>
                    <h1>{branding().name}</h1>
                    <dl class="facts">
                        <dt>Server</dt>
                        <dd>una-rs {discovery().server}</dd>
                        <dt>API</dt>
                        <dd>
                            <For each={discovery().api}>{(v) => <code>{v.prefix}</code>}</For>
                        </dd>
                        <dt>Modules</dt>
                        <dd>{discovery().modules.length} enabled</dd>
                    </dl>
                </Loading>
            </Errored>
        </main>
    );
}

/** Every other path: whatever una-rs's layout says is there. */
export function Resolved() {
    const params = useParams();
    const page = createMemo(() =>
        get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent('/' + (params.path ?? ''))}`),
    );
    return (
        <main>
            <Errored fallback={(e: unknown) => <p class="error">Not found ({why(e)})</p>}>
                <Loading fallback={<p>Loading…</p>}>
                    <h1>{page().title || page().title_key}</h1>
                    <p class="muted">
                        <code>{page().uri}</code>
                    </p>
                    <For each={page().cells}>
                        {(cell) => (
                            <section>
                                <h2>{cell.name}</h2>
                                <ul>
                                    <For each={cell.blocks}>
                                        {(b) => (
                                            <li>
                                                <code>{b.kind}</code> {b.title || b.title_key}
                                            </li>
                                        )}
                                    </For>
                                </ul>
                            </section>
                        )}
                    </For>
                </Loading>
            </Errored>
        </main>
    );
}

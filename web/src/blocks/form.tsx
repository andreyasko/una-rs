/**
 * The `form` block, the twin of crates/una-web/templates/blocks/form.html: a
 * page's sign-in form (`layout.form` of `identity.login`), the card beside a
 * landing's intro, as UNA's splash has it. The server renders it for guests
 * with `method="post"`, so a submit before the app takes over never puts the
 * password in a URL; the app signs in here, asks for the authenticator code
 * when the account has two-factor on, and goes to `/`, the member's home.
 * Other forms are drawn by the member app's forms.
 */
import { createSignal, lazy, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { newBuild, pressed } from '../app/chunks';
import { t } from '../app/i18n';
import { Frame, type BlockProps } from './parts';

type Link = { name: string; path: string; label_key: string };
type Notice = { key: string; links: Link[] };
type Data = { name: string; switch?: Notice | null; notice?: Notice | null };

/** Where the web app has a page NEO names otherwise; the twin of `web_path` in crates/una-web/src/public/render.rs. */
const webPath = (path: string): string => ({ '/register': '/sign-up', '/login': '/sign-in' })[path] ?? path;

/** A notice's words with each `{name}` a link to the page it names. */
function NoticeText(props: { notice: Notice }): JSX.Element {
    const parts = (): (string | Link)[] => {
        let out: (string | Link)[] = [t(props.notice.key)];
        for (const link of props.notice.links) {
            out = out.flatMap((part) =>
                typeof part === 'string' ? part.split(`{${link.name}}`).flatMap((piece, i) => (i === 0 ? [piece] : [link, piece])) : [part],
            );
        }
        return out.filter((part) => part !== '');
    };
    return <>{parts().map((part) => (typeof part === 'string' ? part : <a href={webPath(part.path)}>{t(part.label_key)}</a>))}</>;
}

/** What signing in needs, asked for by the first press. */
const live = pressed(() => import('../landing/sign-in-live'));
const Live = lazy(() => import('../landing/sign-in-live').then((m) => ({ default: m.TwoFactor })));

export function Form(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Data;
    const [error, setError] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [challenge, setChallenge] = createSignal<string | null>(null);
    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            const code = await live.get().catch(() => null);
            if (!code) {
                // Said here, not in a toast, whose own code may not come either. For a new build the frame's reload says it.
                if (!(await newBuild())) setError(t('web.problem.network'));
                return;
            }
            try {
                const step = await code.signIn(String(form.get('email') ?? '').trim(), String(form.get('password') ?? ''));
                if (step.status === 'two_factor_required') setChallenge(step.challenge);
                else code.home();
            } catch (err) {
                setError(code.problem(err));
            }
        } finally {
            setBusy(false);
        }
    };
    return (
        <Show when={d().name === 'identity.login'}>
            <Frame block={props.block} renderer="form">
                <Show
                    when={challenge()}
                    fallback={
                        <form class="stack sign-in-form" method="post" action="/sign-in" data-ui="sign-in-form" onSubmit={submit}>
                            {/* The block's title names the form when it has one. */}
                            <Show when={!props.block.title}>
                                <h2>{t('page.sign_in')}</h2>
                            </Show>
                            <p class="muted">{t('web.sign_in.lead')}</p>
                            <label class="ui-field">
                                <span class="ui-label">{t('form.identity.email')}</span>
                                <input class="ui-input" name="email" type="email" autocomplete="username" required />
                            </label>
                            <label class="ui-field">
                                <span class="ui-label">{t('web.sign_in.password')}</span>
                                <input class="ui-input" name="password" type="password" autocomplete="current-password" required />
                            </label>
                            <a class="small forgot" href="/forgot-password">
                                {t('form.identity.login.password.link')}
                            </a>
                            <Show when={error()}>
                                {(words) => (
                                    <p class="form-error" role="alert" data-ui="form-error">
                                        {words()}
                                    </p>
                                )}
                            </Show>
                            <button class="button primary wide" type="submit" aria-disabled={busy() ? 'true' : undefined}>
                                {t('menu.sign_in')}
                            </button>
                            <Show when={d().switch}>
                                {(n) => (
                                    <p class="muted small center" data-ui="sign-in-switch">
                                        <NoticeText notice={n()} />
                                    </p>
                                )}
                            </Show>
                            <Show when={d().notice}>
                                {(n) => (
                                    <p class="muted small center" data-ui="sign-in-notice">
                                        <NoticeText notice={n()} />
                                    </p>
                                )}
                            </Show>
                        </form>
                    }
                >
                    {(c) => <Live challenge={c()} />}
                </Show>
            </Frame>
        </Show>
    );
}

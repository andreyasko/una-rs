/**
 * The `form` block (`layout.form`) of the forms a guest fills in, the twin of
 * crates/una-web/templates/blocks/form.html:
 *
 * - `identity.login`: a page's sign-in form, the card beside a landing's
 *   intro, as UNA's splash has it. The app signs in here, asks for the
 *   authenticator code when the account has two-factor on, and goes to `/`,
 *   the member's home.
 * - `invites.request` (`/request-invite`): asks for an invitation.
 * - `contact.send` (`/contact`): writes to the site.
 * - `identity.unsubscribe` (`/unsubscribe?token=`): switches off the emails
 *   the link came with, once its button is pressed.
 *
 * The server renders them with `method="post"`, so a submit before the app
 * takes over never puts what was typed in a URL. What each sends with is a
 * chunk of its own, asked for by the first press. Other forms are drawn by
 * the member app's (forms/form.tsx).
 */
import { createSignal, flush, lazy, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { newBuild, pressed } from '../app/chunks';
import { t } from '../app/i18n';
import { activeProfile, me } from '../app/session';
import { Frame, type BlockProps } from './parts';

type Link = { name: string; path: string; label_key: string };
type Notice = { key: string; links: Link[] };
type Data = { name: string; allowed?: boolean; switch?: Notice | null; notice?: Notice | null };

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
/** What the other forms send with, the same way. */
const asking = pressed(() => import('../landing/ask-live'));

/** A form's press: `act` runs with the code it needs once that has come, one press at a time. */
function usePress<M>(code: { get: () => Promise<M> }) {
    const [error, setError] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const press = async (act: (code: M) => Promise<void>) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            const come = await code.get().catch(() => null);
            if (come) await act(come);
            // Said here, not in a toast, whose own code may not come either. For a new build the frame's reload says it.
            else if (!(await newBuild())) setError(t('web.problem.network'));
        } finally {
            setBusy(false);
        }
    };
    return { error, setError, press, busy: () => (busy() ? 'true' : undefined) } as const;
}

const Wrong = (props: { words: string | null }) => (
    <Show when={props.words}>
        {(words) => (
            <p class="form-error" role="alert" data-ui="form-error">
                {words()}
            </p>
        )}
    </Show>
);

function SignIn(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Data;
    const { error, setError, press, busy } = usePress(live);
    const [challenge, setChallenge] = createSignal<string | null>(null);
    const submit = (e: SubmitEvent) => {
        e.preventDefault();
        const form = new FormData(e.currentTarget as HTMLFormElement);
        void press(async (code) => {
            try {
                const step = await code.signIn(String(form.get('email') ?? '').trim(), String(form.get('password') ?? ''));
                if (step.status === 'two_factor_required') setChallenge(step.challenge);
                else code.home();
            } catch (err) {
                setError(code.problem(err));
            }
        });
    };
    return (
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
                    <Wrong words={error()} />
                    <button class="button primary wide" type="submit" aria-disabled={busy()}>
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
    );
}

/** What someone writes in a form of `ASKS`: `rows` makes it a text of many lines, `max` is una-rs's limit in characters. */
type Asked = { name: string; rows?: number; max?: number; optional?: boolean };
type Ask = { ui: string; to: string; fields: Asked[]; own?: boolean };

/**
 * The forms that send what someone writes and then say so, by name; their twins are in the template. `ui` is the
 * page's address too, `to` where una-rs takes it, and the words are `form.<name>.*`. With `own`, a signed-in person
 * finds their name and email filled in, from the `/me` the app holds.
 */
const ASKS: Record<string, Ask> = {
    'invites.request': { ui: 'request-invite', to: '/invites/requests', fields: [{ name: 'name' }, { name: 'email' }, { name: 'note', rows: 3, optional: true }] },
    'contact.send': { ui: 'contact', to: '/contact', fields: [{ name: 'name', max: 150 }, { name: 'email' }, { name: 'subject', max: 250 }, { name: 'body', rows: 8, max: 5000 }], own: true },
};

function AskForm(props: BlockProps): JSX.Element {
    // Said before anything is written: a site may keep the form from guests, or from a role.
    return (
        <Show when={(props.block.data as Data).allowed !== false} fallback={<p class="muted" data-ui="form-denied">{t('problem.permission_denied')}</p>}>
            <Asks block={props.block} />
        </Show>
    );
}

function Asks(props: BlockProps): JSX.Element {
    const name = untrack(() => (props.block.data as Data).name);
    const { ui, to, fields, own } = ASKS[name]!;
    // Read once, and set once as the field's default (a `value` in the JSX is written again with each refusal), so
    // nothing writes over what was typed.
    const mine: Record<string, string | undefined> = untrack(() => (own ? { name: activeProfile()?.display_name, email: me()?.account.email } : {}));
    const { error, setError, press, busy } = usePress(asking);
    const [refused, setRefused] = createSignal<Record<string, string>>({});
    const [sent, setSent] = createSignal(false);
    let said: HTMLParagraphElement | undefined;
    const submit = (e: SubmitEvent) => {
        e.preventDefault();
        const form = e.currentTarget as HTMLFormElement;
        const body = Object.fromEntries(new FormData(form));
        void press(async ({ ask }) => {
            const refusal = await ask(to, body, () => setSent(true));
            setRefused(refusal?.fields ?? {});
            setError(refusal?.words || null);
            flush();
            (refusal ? form.querySelector<HTMLElement>('[aria-invalid="true"]') : said)?.focus();
        });
    };
    const Field = (f: Asked) => {
        const wrong = () => refused()[f.name];
        const id = `${ui}-${f.name}`;
        const known = f.name === 'name' || f.name === 'email' ? f.name : undefined;
        return (
            <label class="ui-field">
                <span class="ui-label">{t(`form.${name}.${f.name}`)}</span>
                {f.rows ? (
                    <textarea class="ui-input" name={f.name} rows={f.rows} maxlength={f.max} required={!f.optional} aria-invalid={wrong() ? 'true' : undefined} aria-describedby={wrong() ? id : undefined} />
                ) : (
                    <input ref={(el) => void (el.defaultValue = mine[f.name] ?? '')} class="ui-input" name={f.name} type={known === 'email' ? 'email' : undefined} autocomplete={known} maxlength={f.max} required={!f.optional} aria-invalid={wrong() ? 'true' : undefined} aria-describedby={wrong() ? id : undefined} />
                )}
                <Show when={wrong()}>
                    {(words) => (
                        <span class="field-error" id={id} data-ui="field-error" data-field={f.name}>
                            {words()}
                        </span>
                    )}
                </Show>
            </label>
        );
    };
    return (
        <Show
            when={!sent()}
            fallback={
                <p role="status" tabindex="-1" data-ui={`${ui}-done`} ref={(el) => (said = el)}>
                    {t(`form.${name}.done`)}
                </p>
            }
        >
            <form class="stack" method="post" action={`/${ui}`} data-ui={`${ui}-form`} onSubmit={submit}>
                <Show when={!props.block.title}>
                    <h2>{t(`block.${name}`)}</h2>
                </Show>
                {fields.map(Field)}
                <Wrong words={error()} />
                <button class="button primary wide" type="submit" data-ui={`${ui}-send`} aria-disabled={busy()}>
                    {t(`form.${name}.submit`)}
                </button>
            </form>
        </Show>
    );
}

/**
 * Whether `token` can be one an email carries: una-rs answers every token alike, so as not to say which it made, and a
 * link cut short is told from its shape (25 bytes in base64url, crates/una-mail/src/unsubscribe.rs).
 */
const mailed = (token: string | null): token is string => !!token && /^[\w-]{34}$/.test(token);

/**
 * An email's unsubscribe link (`identity.unsubscribe`, `/unsubscribe?token=`), signed in or not: one button, as a mail
 * scanner that opens the link must switch nothing off. The server renders the page with no query only, so with no
 * token.
 */
function Unsubscribe(props: BlockProps): JSX.Element {
    const token = () => new URLSearchParams(props.search ?? '').get('token');
    const { error, setError, press, busy } = usePress(asking);
    const [done, setDone] = createSignal(false);
    let said: HTMLParagraphElement | undefined;
    const confirm = () =>
        void press(async ({ ask }) => {
            const refusal = await ask('/email/unsubscribe', { token: token() }, () => setDone(true));
            if (refusal) setError(refusal.words || t('problem.invalid_token'));
            else said?.focus();
        });
    return (
        <div class="stack" data-ui="unsubscribe" data-step={done() ? 'done' : mailed(token()) ? 'ask' : 'no-token'}>
            <Show when={mailed(token())} fallback={<Wrong words={t('problem.invalid_token')} />}>
                <Show
                    when={!done()}
                    fallback={
                        <>
                            <p role="status" tabindex="-1" data-ui="unsubscribe-done" ref={(el) => (said = el)}>
                                {t('web.unsubscribe.done')}
                            </p>
                            <a class="button wide" href="/settings/notifications" data-ui="unsubscribe-settings">
                                {t('web.unsubscribe.settings')}
                            </a>
                        </>
                    }
                >
                    <p>{t('web.unsubscribe.text')}</p>
                    <Wrong words={error()} />
                    <button type="button" class="button primary wide" data-ui="unsubscribe-confirm" aria-disabled={busy()} onClick={confirm}>
                        {t('page.unsubscribe')}
                    </button>
                </Show>
            </Show>
        </div>
    );
}

/** The forms drawn here, by name: what a guest fills in, and for a member too (member/page.tsx). */
const FORMS: Record<string, (props: BlockProps) => JSX.Element> = { 'identity.login': SignIn, 'invites.request': AskForm, 'contact.send': AskForm, 'identity.unsubscribe': Unsubscribe };

/** Whether a member's page draws the form with this block too, not with the member's own renderer (forms/form.tsx). */
export const forEveryone = (name: string): boolean => name in ASKS || name === 'identity.unsubscribe';

export function Form(props: BlockProps): JSX.Element {
    const Drawn = FORMS[(props.block.data as Data).name];
    return Drawn ? (
        <Frame block={props.block} renderer="form">
            <Drawn block={props.block} search={props.search} basePath={props.basePath} />
        </Frame>
    ) : null;
}

/**
 * What an added tab shows (added-tabs.tsx): one of its profile's lists, drawn by the component the list's own page
 * draws it with, which reads on as it is scrolled. A tab shown before is drawn from its first page as it was then and
 * read again behind it; one opened first draws once its rows are in, in the tabs' transition.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { arrive } from '../app/transition';
import { BLOCKS } from '../blocks/registry';
import { useTitle } from '../frame/title';
import { tabPages } from '../member/store';
import { Wait } from '../ui/wait';
import type { ProfileTab } from './added-tabs';

/** `name`: whose page it is, for the browser's tab. */
export function AddedList(props: { tab: ProfileTab; name: string }): JSX.Element {
    const { endpoint, kind } = props.tab;
    const [rows, setRows] = createSignal<unknown>(tabPages.get(endpoint) ?? null);
    const [failed, setFailed] = createSignal<unknown>(null);
    const Component = BLOCKS[kind];
    useTitle(() => t('web.groups.title', { section: props.tab.name, name: props.name }));
    const read = () => {
        setFailed(null);
        const cold = !rows();
        let then = () => {};
        const answered = get(endpoint.replace(/^\/api\/v1/, '')).then(
            (page) => {
                tabPages.set(endpoint, page);
                then = () => setRows(() => page);
            },
            (e: unknown) => {
                then = () => {
                    // What was there stays when it can't be read again.
                    if (cold) setFailed(e);
                };
            },
        );
        if (cold) arrive(answered, () => then());
        else void answered.then(() => then());
    };
    queueMicrotask(read);
    return (
        <section class="profile-section" data-ui="profile-tab" data-tab={props.tab.id} data-kind={kind} aria-label={props.tab.name}>
            <Show when={failed()}>
                <p class="form-error" role="alert" data-ui="profile-list-error">
                    {problemText(failed())}
                </p>
                <div class="actions start">
                    <button type="button" class="button" onClick={read}>
                        {t('web.retry')}
                    </button>
                </div>
            </Show>
            <Show when={rows()} fallback={<Show when={!failed()}>{<Wait />}</Show>}>
                {(page) => (Component ? <Component block={{ kind, title: '', data: page(), endpoint, endless: true }} search="" basePath={props.tab.path} /> : null)}
            </Show>
        </section>
    );
}

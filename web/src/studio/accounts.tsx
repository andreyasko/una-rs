/**
 * Studio > Accounts, skeleton: find a person (`GET /search/profiles`, two
 * characters at least) with the async combobox. What to do with them comes with the area's screens.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { AsyncCombobox, type Option } from '../ui/combobox';
import { t } from '../app/i18n';
import { people, SEARCH_MIN_LENGTH } from '../app/search';
import { Placeholder } from './studio';

export function Accounts(props: { api: string[] }): JSX.Element {
    const [chosen, setChosen] = createSignal<Option | null>(null);
    return (
        <>
            <section class="card">
                <AsyncCombobox
                    label={t('web.studio.accounts.find')}
                    placeholder={t('web.studio.accounts.placeholder')}
                    load={people}
                    minLength={SEARCH_MIN_LENGTH}
                    onChange={setChosen}
                    text={{
                        loading: t('web.search.loading'),
                        failed: t('web.search.failed'),
                        count: (n) => t('web.search.people', { count: n }),
                        empty: (query) => t('web.search.empty', { query }),
                        prompt: t('web.search.prompt'),
                        show: t('web.search.show'),
                    }}
                />
                <Show when={chosen()}>{(o) => <p class="muted">{t('web.studio.accounts.chosen', { name: o().label })}</p>}</Show>
            </section>
            <Placeholder api={props.api} />
        </>
    );
}

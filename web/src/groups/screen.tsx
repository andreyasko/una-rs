/**
 * A group's sections other than its timeline (About, Members, Content,
 * Settings), shown by the group's layout page in its timeline's place,
 * under the header that stays (`GroupSection`, docs/web-member-groups.md,
 * "One page per group"); and the pages the member app shows itself: the
 * landing of an invite link (`/groups/{id}/join?token=`) and a new group
 * (`/groups/new`).
 */
import { createSignal, Match, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { navigate, useSearchParams } from '../app/router';
import { useTitle } from '../frame/title';
import * as api from './api';
import { sectionPath, type Section, type Screen } from './routes';
import { Content } from './content';
import { dateWords, GroupMark, refresh, visibilityWords } from './header';
import { Members } from './members';
import { type Group, type MemberStatus } from './model';
import { GroupForm } from './settings';
import { groupOf, keepGroup } from './store';

export function GroupScreen(props: { screen: Screen }): JSX.Element {
    const id = () => (props.screen.kind === 'new' ? null : props.screen.id);
    return (
        <Switch>
            <Match when={props.screen.kind === 'new'}>
                <NewGroup />
            </Match>
            <Match when={props.screen.kind === 'join' && id()} keyed>
                {(g) => <JoinByLink id={g} />}
            </Match>
        </Switch>
    );
}

/**
 * A section of the group's page: in the timeline's place, under the group's header, which the page keeps as
 * it was (member/page.tsx). Names the tab after the section and the group.
 */
export function GroupSection(props: { group: Group; section: Exclude<Section, 'timeline'> }): JSX.Element {
    const [params] = useSearchParams();
    const g = () => props.group;
    useTitle(() => t('web.groups.title', { section: t(`web.groups.section.${props.section}`), name: g().display_name }));
    return (
        <div class="group-section-place" data-ui="group-screen" data-section={props.section} data-id={g().id}>
            <Switch>
                <Match when={props.section === 'about'}>
                    <About group={g()} />
                </Match>
                <Match when={props.section === 'members'}>
                    <Members group={g()} status={(params.status ?? 'active') as MemberStatus} />
                </Match>
                <Match when={props.section === 'content'}>
                    <Content group={g()} kind={params.kind} />
                </Match>
                <Match when={props.section === 'settings'}>
                    <Show
                        when={g().viewer?.can_edit}
                        fallback={
                            <p class="muted" data-ui="group-settings-denied">
                                {t('problem.permission_denied')}
                            </p>
                        }
                    >
                        <section class="group-section" data-ui="group-settings">
                            <h2>{t('web.groups.section.settings')}</h2>
                            {/* Keyed by the group's id alone: an answer to a save doesn't reset what is typed. */}
                            <GroupForm group={g()} />
                        </section>
                    </Show>
                </Match>
            </Switch>
        </div>
    );
}

/** What the group is: its description, who may see it, join and post, how many are in it, since when. */
function About(props: { group: Group }): JSX.Element {
    const g = () => props.group;
    return (
        <section class="group-section" data-ui="group-about">
            <h2 class="visually-hidden">{t('web.groups.section.about')}</h2>
            <Show when={g().about} fallback={<p class="muted">{t('web.groups.about.empty')}</p>}>
                <p class="about group-about-text">{g().about}</p>
            </Show>
            <dl class="facts group-about-facts">
                <dt>{t('form.groups.visibility')}</dt>
                <dd data-fact="visibility">{visibilityWords(g())}</dd>
                <dt>{t('form.groups.join_policy')}</dt>
                <dd data-fact="join_policy">{t(`form.groups.join_policy.${g().join_policy}`)}</dd>
                <dt>{t('form.groups.post_policy')}</dt>
                <dd data-fact="post_policy">{t(`form.groups.post_policy.${g().post_policy}`)}</dd>
                <dt>{t('web.groups.section.members')}</dt>
                <dd data-fact="members">
                    <a href={sectionPath(g().id, 'members')}>{t('web.groups.members', { count: g().member_count })}</a>
                </dd>
                <dt>{t('web.groups.about.created')}</dt>
                <dd data-fact="created">
                    <time datetime={g().created_at}>{dateWords(g().created_at)}</time>
                </dd>
            </dl>
        </section>
    );
}

/** An invite link's landing: the group when the viewer may see it, and Join, which spends the link once. */
function JoinByLink(props: { id: string }): JSX.Element {
    const [params] = useSearchParams();
    const [group, setGroup] = createSignal<Group | null>(groupOf(props.id) ?? null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    useTitle(() => t('web.groups.join_link.title'));
    // A secret group isn't the viewer's to see until they are in: the page then names no group.
    api.group(props.id).then(
        (g) => setGroup(keepGroup(g)),
        () => {},
    );
    const member = () => group()?.viewer?.status === 'active';
    const join = async () => {
        const token = params.token;
        if (busy() || !token) return;
        setBusy(true);
        setError(null);
        try {
            await api.join(props.id, token);
            await refresh(props.id);
            navigate(`/groups/${props.id}`, { replace: true });
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };
    return (
        <div class="page narrow group-page" data-ui="group-join-link">
            <div class="group-landing">
                <GroupMark name={group()?.display_name ?? '?'} size="large" />
                <h1>{group()?.display_name ?? t('web.groups.join_link.title')}</h1>
                <Show when={group()}>{(g) => <p class="muted">{t('web.groups.members', { count: g().member_count })}</p>}</Show>
                <Show
                    when={!member()}
                    fallback={
                        <>
                            <p data-ui="group-join-link-member">{t('web.groups.join_link.member')}</p>
                            <a class="button primary" href={`/groups/${props.id}`}>
                                {t('web.groups.join_link.open')}
                            </a>
                        </>
                    }
                >
                    <Show
                        when={params.token}
                        fallback={
                            <p class="form-error" role="alert">
                                {t('problem.invalid_token')}
                            </p>
                        }
                    >
                        <p>{t('web.groups.join_link.text')}</p>
                        <button type="button" class="button primary" data-ui="group-join-link-join" aria-disabled={busy() ? 'true' : undefined} onClick={() => void join()}>
                            {t('web.groups.join')}
                        </button>
                    </Show>
                </Show>
                <Show when={error()}>
                    <p class="form-error" role="alert" data-ui="group-join-link-error">
                        {problemText(error())}
                    </p>
                </Show>
            </div>
        </div>
    );
}

function NewGroup(): JSX.Element {
    useTitle(() => t('page.new_group'));
    return (
        <div class="page narrow group-page" data-ui="group-new">
            <h1>{t('page.new_group')}</h1>
            <GroupForm group={null} />
        </div>
    );
}

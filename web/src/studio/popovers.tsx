/**
 * Popovers opened from the Studio Top Bar on intent: the categorized App
 * Switcher (UNA PHP's launcher browser) and Studio operational notices.
 */
import { For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { attachGlider } from '../app/glider';
import { t } from '../app/i18n';
import { me } from '../app/session';
import { Popover } from '../ui/popover';
import { may } from './access';
import { areaPath, type Area } from './areas';
import { AppBadge } from './icons';
import type { StudioShell } from './launcher';

export function AppSwitcherPopover(props: {
    shell: StudioShell;
    currentSlug: string;
    trigger: JSX.Element;
    label: string;
    opened?: boolean;
}): JSX.Element {
    let api: { close: () => void } | undefined;
    let detach: (() => void) | undefined;
    onCleanup(() => detach?.());
    const grouped = () => {
        const apps = props.shell.visibleApps();
        return props.shell
            .categories()
            .map((cat) => ({ cat, items: apps.filter((a) => props.shell.categoryOf(a) === cat.key) }))
            .filter((g) => g.items.length > 0);
    };
    return (
        <Popover
            trigger={props.trigger}
            triggerClass="button ghost small studio-switcher-btn"
            label={props.label}
            title={t('web.studio.apps_switcher')}
            ui="studio-switcher"
            wide
            openOnMount={props.opened}
            api={(a) => (api = a)}
        >
            <div
                class="switcher-body"
                ref={(el: HTMLElement) => {
                    detach?.();
                    detach = attachGlider(el, '.switcher-home, .switcher-item');
                }}
            >
                <a
                    href="/studio"
                    class="switcher-home"
                    aria-current={props.currentSlug === 'home' ? 'page' : undefined}
                    data-ui="switcher-home"
                    onClick={() => api?.close()}
                >
                    <AppBadge icon="home" size="sm" />
                    <span>{t('web.studio.area.home')}</span>
                </a>
                <For each={grouped()}>
                    {({ cat, items }) => (
                        <div class="switcher-group" data-category={cat.key}>
                            <p class="eyebrow">{cat.label}</p>
                            <ul class="switcher-list">
                                <For each={items}>
                                    {(a: Area) => {
                                        const count = () => (a.notice ? props.shell.noticeCount(a.notice) : 0);
                                        return (
                                            <li>
                                                <a
                                                    href={areaPath(a.slug)}
                                                    class="switcher-item"
                                                    data-ui="switcher-app"
                                                    data-area={a.slug}
                                                    aria-current={props.currentSlug === a.slug ? 'page' : undefined}
                                                    onClick={() => api?.close()}
                                                >
                                                    <AppBadge icon={a.icon} category={a.category} size="sm" />
                                                    <span class="grow">{t(`web.studio.area.${a.slug}`)}</span>
                                                    <Show when={count() > 0}>
                                                        <span class="badge" aria-hidden="true">
                                                            {count() >= 100 ? '99+' : count()}
                                                        </span>
                                                    </Show>
                                                </a>
                                            </li>
                                        );
                                    }}
                                </For>
                            </ul>
                        </div>
                    )}
                </For>
            </div>
        </Popover>
    );
}

export function StudioNoticesPopover(props: {
    shell: StudioShell;
    trigger: JSX.Element;
    label: string;
    opened?: boolean;
}): JSX.Element {
    let api: { close: () => void } | undefined;
    let detach: (() => void) | undefined;
    onCleanup(() => detach?.());
    const rows = () => {
        const n = props.shell.notices?.data();
        if (!n) return [];
        const list: { key: 'moderation' | 'failed_jobs' | 'invite_requests'; count: number; href?: string }[] = [];
        if (n.moderation > 0) list.push({ key: 'moderation', count: n.moderation, href: '/studio/moderation' });
        if (n.failed_jobs > 0) list.push({ key: 'failed_jobs', count: n.failed_jobs, href: may(me(), 'listJobs') ? '/studio/jobs?status=dead' : undefined });
        if (n.invite_requests > 0) list.push({ key: 'invite_requests', count: n.invite_requests });
        return list;
    };
    return (
        <Popover
            trigger={props.trigger}
            triggerClass="button icon studio-notices-btn"
            label={props.label}
            title={t('web.studio.home.attention')}
            ui="studio-notices"
            openOnMount={props.opened}
            api={(a) => (api = a)}
        >
            <Show when={rows().length > 0} fallback={<p class="muted" data-ui="studio-notices-empty">{t('web.studio.home.nothing_waiting')}</p>}>
                <ul class="rows">
                    <For each={rows()}>
                        {(item) => (
                            <li class="row">
                                <Show
                                    when={item.href}
                                    fallback={
                                        <span class="grow">
                                            <strong>{item.count >= 100 ? '99+' : item.count}</strong>{' '}
                                            {t(`web.studio.home.notice.${item.key}`, { count: item.count })}
                                        </span>
                                    }
                                >
                                    {(href) => (
                                        <a href={href()} class="studio-notice-link grow" onClick={() => api?.close()}>
                                            <strong>{item.count >= 100 ? '99+' : item.count}</strong>{' '}
                                            {t(`web.studio.home.notice.${item.key}`, { count: item.count })}
                                        </a>
                                    )}
                                </Show>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </Popover>
    );
}

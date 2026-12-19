/**
 * The `categories` blocks (`discussions.categories`, `posts.categories`), the twin of
 * crates/una-web/templates/blocks/categories.html.
 *
 * Desktop renders vertical canonical MenuRows with a 150ms sliding highlight
 * glider and Structural Count Pills; mobile/guest compact columns transform
 * the same semantic list into horizontal soft-accent filter chips with
 * focus-ring clearance.
 */
import { createMemo, For, onCleanup, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { attachGlider } from '../app/glider';
import { t } from '../app/i18n';
import { CardGlyph, categoryGlyph } from '../cards/glyphs';
import { Frame, type BlockProps } from './parts';

type Category = Schemas['DiscussionCategory'] & { icon?: string | null; count?: number | null };

export function Categories(props: BlockProps): JSX.Element {
    // Keep stable item references across /layout/resolve refreshes so Solid's <For> never tears down or
    // recreates the category links (or snaps the sliding active indicator) when switching categories.
    const categories = createMemo<Category[]>((prev = []) => {
        const next = Array.isArray(props.block.data) ? (props.block.data as Category[]) : [];
        if (
            prev.length === next.length &&
            prev.every((p, i) => {
                const n = next[i]!;
                return p.id === n.id && p.name === n.name && p.parent_id === n.parent_id && p.icon === n.icon && p.count === n.count;
            })
        ) {
            return prev;
        }
        return next;
    });
    const hasIcons = () => categories().some((c) => !!c.icon);
    // The page the links filter (the server's `target`): this one when it shows the list, else the list's own.
    // The module whose list they filter (`posts` for `posts.categories`), whose words name "all of them".
    const module = () => props.block.kind.split('.')[0] ?? 'discussions';
    const target = () => props.block.target || `/${module()}`;
    const trim = (path: string) => path.replace(/\/+$/, '') || '/';
    const here = () => props.basePath !== undefined && trim(props.basePath) === trim(target());
    const active = () => (here() && props.search ? new URLSearchParams(props.search).get('category') : null);
    // On the list's page a link keeps the address's other values (its order); elsewhere it starts afresh.
    const href = (category: string | null) => {
        const q = new URLSearchParams(here() ? (props.search ?? '') : '');
        q.delete('category');
        q.delete('cursor');
        if (category) q.set('category', category);
        const query = q.toString();
        return query ? `${target()}?${query}` : target();
    };
    let navRef: HTMLElement | undefined;
    let detach: (() => void) | undefined;
    onSettled(() => {
        if (navRef) detach = attachGlider(navRef, '.u-menu-row');
    });
    onCleanup(() => detach?.());

    return (
        <Show when={categories().length > 0}>
        <Frame block={props.block} renderer="categories">
            <nav
                class="u-menu categories-nav"
                aria-label={t('web.categories')}
                data-vt-nav={here() ? '' : undefined}
                data-vt-skip={here() ? '' : undefined}
                ref={(el: HTMLElement) => (navRef = el)}
            >
                <a
                    class="u-menu-row categories-item"
                    href={href(null)}
                    aria-current={here() && active() === null ? 'page' : undefined}
                >
                    <Show when={hasIcons()}>
                        <span class="u-menu-row-chip" aria-hidden="true">
                            <CardGlyph name="layout-grid" size={20} class="categories-icon" />
                        </span>
                    </Show>
                    <span class="u-menu-row-label">{t(`web.${module()}.all_categories`)}</span>
                </a>
                <For each={categories()}>
                    {(c) => (
                        <a
                            class="u-menu-row categories-item"
                            href={href(c.id)}
                            data-child={c.parent_id ? 'true' : undefined}
                            aria-current={here() && active() === c.id ? 'page' : undefined}
                        >
                            <Show when={hasIcons()}>
                                <span class="u-menu-row-chip" aria-hidden="true">
                                    <CardGlyph name={categoryGlyph(c.icon)} size={20} class="categories-icon" />
                                </span>
                            </Show>
                            <span class="u-menu-row-label">{c.name}</span>
                            <Show when={c.count && c.count > 0}>
                                <span class="u-count">{c.count}</span>
                            </Show>
                        </a>
                    )}
                </For>
            </nav>
        </Frame>
        </Show>
    );
}

export const CategoriesBlock = Categories;

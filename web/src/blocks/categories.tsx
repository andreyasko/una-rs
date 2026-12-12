/**
 * The `categories` block (`discussions.categories`), the twin of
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
    const hasSearch = () => props.search !== undefined;
    const base = () => props.basePath || '/discussions';
    const active = () => (props.search ? new URLSearchParams(props.search).get('category') : null);
    let navRef: HTMLElement | undefined;
    let detach: (() => void) | undefined;
    onSettled(() => {
        if (navRef) detach = attachGlider(navRef, '.u-menu-row');
    });
    onCleanup(() => detach?.());

    return (
        <Frame block={props.block} renderer="categories">
            <nav
                class="u-menu categories-nav"
                aria-label={t('web.discussions.categories')}
                data-vt-nav={hasSearch() ? '' : undefined}
                data-vt-skip={hasSearch() ? '' : undefined}
                ref={(el: HTMLElement) => (navRef = el)}
            >
                <a
                    class="u-menu-row categories-item"
                    href={base()}
                    aria-current={hasSearch() && active() === null ? 'page' : undefined}
                >
                    <Show when={hasIcons()}>
                        <span class="u-menu-row-chip" aria-hidden="true">
                            <CardGlyph name="layout-grid" size={20} class="categories-icon" />
                        </span>
                    </Show>
                    <span class="u-menu-row-label">{t('web.discussions.all_categories')}</span>
                </a>
                <For each={categories()}>
                    {(c) => (
                        <a
                            class="u-menu-row categories-item"
                            href={`${base()}?category=${encodeURIComponent(c.id)}`}
                            data-child={c.parent_id ? 'true' : undefined}
                            aria-current={hasSearch() && active() === c.id ? 'page' : undefined}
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
    );
}

export const CategoriesBlock = Categories;

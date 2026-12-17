/**
 * The `intro` block, the twin of crates/una-web/templates/blocks/intro.html:
 * a landing's picture, title and slogan (UNA's splash, set in its Designer),
 * in the viewer's language when the block has it; the server renders the
 * default. A member gets the way to their dashboard under it, where a guest
 * has the page's sign-in form beside it.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { catalog, t } from '../app/i18n';
import { Frame, type BlockProps } from './parts';

type Words = { title: string; slogan?: string };
type Data = Words & { illustration?: boolean; signed_in?: boolean; translations?: Record<string, Words> };

/** NEO's splash illustration (illustration-shapes.ts): four tiles of basic shapes, drawn in the site's tones. */
function Art(): JSX.Element {
    return (
        <svg class="intro-art" viewBox="0 0 200 200" aria-hidden="true">
            <rect class="tone-muted" x="4" y="4" width="92" height="92" rx="24" />
            <circle class="tone-primary" cx="50" cy="50" r="26" />
            <path class="tone-accent" d="M104 96V4A92 92 0 0 1 196 96Z" />
            <circle class="tone-strong" cx="180" cy="20" r="12" />
            <path class="tone-strong" d="M4 104A46 46 0 0 0 96 104Z" />
            <path class="tone-muted" d="M4 196A46 46 0 0 1 96 196Z" />
            <path class="tone-muted" fill-rule="evenodd" d="M104 150a46 46 0 1 0 92 0a46 46 0 1 0-92 0ZM120 150a30 30 0 1 0 60 0a30 30 0 1 0-60 0Z" />
            <circle class="tone-primary" cx="150" cy="150" r="16" />
        </svg>
    );
}

export function Intro(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Data;
    const words = (): Words => d().translations?.[catalog()?.locale ?? ''] ?? d();
    return (
        <Frame block={props.block} renderer="intro" surface="canvas">
            <div class="intro" data-ui="landing-intro">
                <Show when={d().illustration}>
                    <Art />
                </Show>
                <h1>{words().title}</h1>
                <Show when={words().slogan}>
                    <p class="lead">{words().slogan}</p>
                </Show>
                <Show when={d().signed_in}>
                    <p class="actions">
                        <a class="button primary" href="/dashboard" data-ui="landing-dashboard">
                            {t('menu.dashboard')}
                        </a>
                    </p>
                </Show>
            </div>
        </Frame>
    );
}

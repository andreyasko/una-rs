/**
 * The `intro` block, the twin of crates/una-web/templates/blocks/intro.html:
 * a landing's title and slogan (UNA's splash, set in its Designer), in the
 * viewer's language when the block has it; the server renders the default.
 * It has a picture (basic shapes over the words, or a phone with a sample
 * feed beside them) and may have a button to anywhere. A member gets the way
 * to their dashboard under it, where a guest may have a sign-in form beside.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { catalog, t } from '../app/i18n';
import { Icon } from '../frame/icon';
import { Frame, type BlockProps } from './parts';

type Words = { title: string; slogan?: string; action?: string };
type Data = Omit<Words, 'action'> & {
    illustration?: boolean;
    picture?: 'shapes' | 'phone';
    action?: { label: string; href: string } | null;
    signed_in?: boolean;
    translations?: Record<string, Words>;
};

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

/** A sample post's words, with its mentions and hashtags in the accent. */
function Sample(props: { text: string }): JSX.Element {
    return (
        <For each={props.text.split(' ')}>
            {(word, i) => (
                <>
                    {i() ? ' ' : ''}
                    <Show when={/^[@#]/.test(word)} fallback={word}>
                        <span class="phone-tag">{word.replace(',', '')}</span>
                        {word.includes(',') ? ',' : ''}
                    </Show>
                </>
            )}
        </For>
    );
}

function Author(props: { name: string; time: string }): JSX.Element {
    return (
        <div class="phone-author">
            <span class="phone-face">
                <Icon name="user" />
            </span>
            <span>
                <b>{t(props.name)}</b>
                <small>{t(props.time)}</small>
            </span>
        </div>
    );
}

function Acts(): JSX.Element {
    return (
        <div class="phone-acts">
            <span>
                <Icon name="thumbs-up" />
                {t('intro.phone.like')}
            </span>
            <span>
                <Icon name="message-square" />
                {t('intro.phone.comment')}
            </span>
            <span>
                <Icon name="share-2" />
                {t('intro.phone.share')}
            </span>
        </div>
    );
}

/** A phone with a feed of two sample posts: a picture, so nothing in it is read out or takes a press. */
function Phone(): JSX.Element {
    return (
        <div class="intro-stage" aria-hidden="true">
            <div class="phone">
                <div class="phone-screen">
                    <div class="phone-top">
                        <i />
                        <i />
                        <b />
                        <i />
                        <i />
                    </div>
                    <div class="phone-bar">
                        <i />
                        <span>
                            <Icon name="search" />
                        </span>
                        <span>
                            <Icon name="plus" />
                        </span>
                    </div>
                    <div class="phone-post">
                        <Author name="intro.phone.name" time="intro.phone.time" />
                        <p>
                            <Sample text={t('intro.phone.text')} />
                        </p>
                        <div class="phone-media" />
                        <Acts />
                    </div>
                    <div class="phone-post">
                        <Author name="intro.phone.name_two" time="intro.phone.time_two" />
                        <div class="phone-story">
                            <div>
                                <b>{t('intro.phone.title_two')}</b>
                                <p>{t('intro.phone.text_two')}</p>
                            </div>
                            <div class="phone-media" />
                        </div>
                        <Acts />
                    </div>
                    <div class="phone-tabs">
                        <Icon name="house" />
                        <Icon name="message-circle" />
                        <Icon name="users" />
                        <Icon name="bell" />
                        <Icon name="circle-user-round" />
                    </div>
                </div>
            </div>
        </div>
    );
}

/** The title, the slogan and where to go from here. */
function Opening(props: { data: Data }): JSX.Element {
    const own = () => props.data.translations?.[catalog()?.locale ?? ''];
    const words = () => own() ?? props.data;
    return (
        <>
            <h1>{words().title}</h1>
            <Show when={words().slogan}>
                <p class="lead">{words().slogan}</p>
            </Show>
            <Show when={props.data.action || props.data.signed_in}>
                <p class="actions">
                    <Show when={props.data.action}>
                        {(action) => (
                            <a class="button primary large" href={action().href} data-ui="landing-action">
                                {own()?.action ?? action().label}
                            </a>
                        )}
                    </Show>
                    <Show when={props.data.signed_in}>
                        <a class={props.data.action ? 'button large' : 'button primary'} href="/dashboard" data-ui="landing-dashboard">
                            {t('menu.dashboard')}
                        </a>
                    </Show>
                </p>
            </Show>
        </>
    );
}

export function Intro(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Data;
    return (
        <Frame block={props.block} renderer="intro" surface="canvas">
            <Show
                when={d().illustration && d().picture === 'phone'}
                fallback={
                    <div class="intro" data-ui="landing-intro">
                        <Show when={d().illustration}>
                            <Art />
                        </Show>
                        <Opening data={d()} />
                    </div>
                }
            >
                <div class="intro intro-with-phone" data-ui="landing-intro">
                    <div class="intro-words">
                        <Opening data={d()} />
                    </div>
                    <Phone />
                </div>
            </Show>
        </Frame>
    );
}

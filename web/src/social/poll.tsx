/**
 * A poll on an item, for a member: its answers as a group of radio buttons
 * and a Vote button while they may still vote, then how the votes went
 * (docs/web-member-compose.md, "Polls").
 *
 * - **A vote is final.** una-rs counts it once and for good (`PUT
 *   /polls/{id}/vote`, `already_voted` after), so it is a choice and then a
 *   press, never a press on an answer, and the form says so. The answer is
 *   the poll with the vote counted, which the view then shows, with focus on
 *   it and "Your vote is counted" said once. A refusal is said in the poll,
 *   and `already_voted` (voted in another tab) shows the poll as it is now.
 * - **The results** are shown once the viewer voted or may not vote, and,
 *   where the poll shows them to everyone, when asked for before voting
 *   ("See results", and back). A poll that hides them until one votes says
 *   so.
 * - **Live.** The poll is part of the item's card, which the change stream
 *   answers anew when someone votes (its count is in the activity's
 *   version): the view follows the page's copy, unless that hasn't heard of
 *   the viewer's own vote yet.
 * - **Its author removes it** (`DELETE /polls/{id}`), after the same
 *   question a delete asks (ask.tsx); focus then goes to the item.
 */
import { createEffect, createSignal, createUniqueId, For, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem } from '../app/api';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { share } from '../member/model';
import * as api from './api';
import { followed, pollMode } from './state';
import { refusalWords } from './words';

const Ask = lazy(patient(() => import('./ask').then((m) => ({ default: m.Ask }))));

/** How the votes went: each answer's share when the viewer may see it, theirs marked, and how many voted. */
function Results(props: { poll: api.Poll }): JSX.Element {
    const voted = () => props.poll.viewer?.voted ?? null;
    return (
        <>
            <ul class="poll-options" data-ui="poll-results">
                <For each={props.poll.options}>
                    {(o) => (
                        <li class={voted() === o.id ? 'voted' : undefined} data-option={o.id}>
                            <span class="poll-title">
                                {o.title}
                                <Show when={voted() === o.id}>
                                    <span class="chip accent">{t('web.poll.yours')}</span>
                                </Show>
                            </span>
                            <Show when={props.poll.results_visible && o.votes != null}>
                                <span class="poll-share" data-ui="poll-share">
                                    {t('web.poll.share', { percent: share(o.votes, props.poll.voters) })}
                                </span>
                                <progress max="100" value={share(o.votes, props.poll.voters)} aria-hidden="true" />
                            </Show>
                        </li>
                    )}
                </For>
            </ul>
            <p class="muted poll-voters" data-ui="poll-voters">
                {t('web.poll.voters', { count: props.poll.voters })}
                <Show when={!props.poll.results_visible}> · {t('web.poll.hidden')}</Show>
            </p>
        </>
    );
}

export function PollBox(props: { poll: api.Poll; own: boolean }): JSX.Element {
    const [poll, setPoll] = createSignal(props.poll);
    const [asked, setAsked] = createSignal(false);
    const [choice, setChoice] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<string>('');
    const [said, setSaid] = createSignal('');
    const [removing, setRemoving] = createSignal(false);
    const [removed, setRemoved] = createSignal(false);
    const id = createUniqueId();
    let root: HTMLElement | undefined;

    // The page's copy changed (someone voted, the stream answered the item anew): shown, unless a vote is on its way.
    createEffect(
        () => props.poll,
        (came) => {
            if (!busy()) setPoll((now) => followed(now, came));
        },
    );

    const mode = () => pollMode(poll(), asked());
    const focusIn = (selector: string) => queueMicrotask(() => requestAnimationFrame(() => root?.querySelector<HTMLElement>(selector)?.focus()));
    const show = (results: boolean) => {
        setAsked(results);
        setError('');
        focusIn(results ? '[data-ui="poll-back"]' : '[data-ui="poll-choice"]:checked, [data-ui="poll-choice"]');
    };

    const vote = async (e: SubmitEvent) => {
        e.preventDefault();
        const option = choice();
        if (busy()) return;
        if (!option) {
            setError(t('web.poll.choose'));
            focusIn('[data-ui="poll-choice"]');
            return;
        }
        setBusy(true);
        setError('');
        try {
            setPoll(await api.votePoll(poll().id, option));
            setSaid(t('web.poll.counted'));
            focusIn('[data-ui="poll-results-box"]');
        } catch (e) {
            if (e instanceof Problem && e.code === 'already_voted') {
                // Voted elsewhere meanwhile: the poll as it is now.
                const now = await api.poll(poll().id).catch(() => null);
                if (now) setPoll(now);
            }
            setError(refusalWords(e));
        } finally {
            setBusy(false);
        }
    };

    // The poll and its button go: the dialog gives focus to the item it was on.
    const itemOf = () => {
        const item = root?.closest<HTMLElement>('article');
        if (item && !item.hasAttribute('tabindex')) item.tabIndex = -1;
        return item;
    };
    const removedNow = () => setRemoved(true);

    return (
        <Show when={!removed()}>
            <section class="poll" data-ui="poll" data-poll={poll().id} data-mode={mode()} aria-labelledby={`${id}-q`} ref={(el: HTMLElement) => (root = el)}>
                <p class="poll-question" id={`${id}-q`}>
                    {poll().question}
                </p>
                <Show
                    when={mode() === 'vote'}
                    fallback={
                        <div class="poll-shown" tabindex="-1" data-ui="poll-results-box">
                            <Results poll={poll()} />
                            <Show when={asked() && pollMode(poll(), false) === 'vote'}>
                                <div class="actions poll-actions">
                                    <button type="button" class="button small" data-ui="poll-back" onClick={() => show(false)}>
                                        {t('web.poll.back')}
                                    </button>
                                </div>
                            </Show>
                        </div>
                    }
                >
                    <form class="poll-form" data-ui="poll-form" onSubmit={vote}>
                        <fieldset class="poll-choices" aria-describedby={`${id}-final`}>
                            <legend class="visually-hidden">{poll().question}</legend>
                            <ul class="poll-options">
                                <For each={poll().options}>
                                    {(o) => (
                                        <li>
                                            <label class="poll-choice">
                                                <input type="radio" name={`${id}-choice`} value={o.id} data-ui="poll-choice" checked={choice() === o.id} onChange={() => setChoice(o.id)} />
                                                <span class="poll-title">{o.title}</span>
                                            </label>
                                        </li>
                                    )}
                                </For>
                            </ul>
                        </fieldset>
                        <p class="muted poll-voters" data-ui="poll-voters">
                            {t('web.poll.voters', { count: poll().voters })}
                            <span id={`${id}-final`}> · {t('web.poll.final')}</span>
                        </p>
                        <div class="actions poll-actions">
                            <button type="submit" class="button small primary" data-ui="poll-vote" aria-disabled={busy() ? 'true' : undefined}>
                                {busy() ? t('web.poll.voting') : t('web.poll.vote')}
                            </button>
                            <Show when={poll().results_visible}>
                                <button type="button" class="button small" data-ui="poll-see" onClick={() => show(true)}>
                                    {t('web.poll.results')}
                                </button>
                            </Show>
                        </div>
                    </form>
                </Show>
                <Show when={error()}>
                    <p class="form-error" role="alert" data-ui="poll-error">
                        {error()}
                    </p>
                </Show>
                <p class="visually-hidden" role="status" data-ui="poll-said">
                    {said()}
                </p>
                <Show when={props.own}>
                    <div class="actions poll-actions">
                        <button type="button" class="button small" data-ui="poll-remove" onClick={() => setRemoving(true)}>
                            {t('web.poll.remove')}
                        </button>
                    </div>
                </Show>
                <Show when={removing()}>
                    <Loading>
                        <Ask
                            kind="delete"
                            what="poll"
                            id={poll().id}
                            remove={() => api.deletePoll(poll().id)}
                            opener={root?.querySelector<HTMLElement>('[data-ui="poll-remove"]') ?? null}
                            onClosed={() => setRemoving(false)}
                            onRemoved={removedNow}
                            removedFocus={itemOf}
                        />
                    </Loading>
                </Show>
            </section>
        </Show>
    );
}

/**
 * React, on an item's or a comment's bar, with how many have, as UNA's and
 * NEO's: a press gives the site's first reaction or takes the viewer's
 * back, and the others are in a bar over the page (ui/reaction-picker.tsx,
 * loaded on intent) that opens
 *
 * - when a mouse or a pen rests on the button (`OPEN_MS`), and closes a
 *   moment after it leaves both (`CLOSE_MS`), so passing over opens nothing
 *   and the way from the button to the bar doesn't close it;
 * - on a long press of a finger or a pen (`HOLD_MS`), whose lift then does
 *   nothing;
 * - on ArrowDown or ArrowUp, with focus in it, also when it is open already:
 *   the mouse resting on the button neither takes focus back out nor closes
 *   what the keyboard or a finger opened;
 * - by a button of its own that only a screen reader meets, for a touch
 *   screen's, whose gestures are none of these.
 *
 * Where the choice can't open (its code or the site's kinds didn't come), a
 * finger and the keyboard are told why; the mouse, which asked for nothing,
 * isn't. The button is one element while a reaction may be given, so a press
 * always lands. The count is the group's other button, which opens who reacted,
 * and is all there is where none may be given.
 */
import { createEffect, createSignal, flush, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { failed, pressed as onPress } from '../app/chunks';
import { has, t } from '../app/i18n';
import { Icon } from '../frame/icon';

export const OPEN_MS = 500;
export const CLOSE_MS = 300;
export const HOLD_MS = 500;
/** How far a finger may move and still be holding. */
const HOLD_SLACK = 10;
/** How long after the finger that held is lifted its click may still come. */
const LIFT_MS = 300;

const GLYPHS: Record<string, string> = { like: '👍', love: '❤️', laugh: '😄', wow: '😮', sad: '😢', angry: '😠' };
export const glyph = (kind: string) => (Object.hasOwn(GLYPHS, kind) ? GLYPHS[kind]! : '★');
export const kindName = (kind: string) => (has(`reaction.${kind}`) ? t(`reaction.${kind}`) : kind);

const picker = onPress(() => import('../ui/reaction-picker'));

export function ReactButton(props: {
    size: 'mini' | 'small';
    /** No reaction may be given: one's own can be taken back, and with none of one's own there is only the count. */
    closed?: boolean;
    /** The site's kinds, its default first; null until they are known. */
    kinds: string[] | null;
    /** Asks for the kinds, while they aren't known. */
    ask?: () => Promise<string[]>;
    given: string | null;
    count: number;
    /** A write is on its way: said, not drawn, as the button still takes a press. */
    busy?: boolean;
    /** Who reacted is open. */
    listing?: boolean;
    onReact: (kind: string | null) => void;
    onList: () => void;
}): JSX.Element {
    const [open, setOpen] = createSignal<'pointer' | 'touch' | 'keyboard' | null>(null);
    const [mod, setMod] = createSignal<Awaited<ReturnType<typeof picker.get>> | null>(null);
    const first = () => props.kinds?.[0] ?? 'like';
    /** There are others to choose from, or may be: the kinds aren't known yet. */
    const choice = () => !props.closed && (props.kinds ? props.kinds.length > 1 : !!props.ask);
    let button: HTMLButtonElement | undefined;
    /** The button as it is drawn now: it goes while none may be given, and is another when it's back. */
    const at = () => button!;
    let timer = 0;
    let held: { x: number; y: number } | null = null;
    /** The finger that opened the choice is still down, or its click still to come. A lift that brings no click ends it too (`LIFT_MS`). */
    let lifting = false;
    let lift = 0;
    onCleanup(() => {
        clearTimeout(timer);
        clearTimeout(lift);
    });

    const kinds = () => (props.kinds || !props.ask ? Promise.resolve(props.kinds ?? []) : props.ask());
    const warm = () => {
        void picker.get().catch(() => {});
        void kinds().catch(() => {});
    };
    const later = (ms: number, run: () => void) => {
        clearTimeout(timer);
        timer = window.setTimeout(run, ms);
    };
    const show = (by: 'pointer' | 'touch' | 'keyboard') => {
        if (!choice()) return;
        void Promise.all([picker.get(), kinds()]).then(
            ([m, all]) => {
                // Reactions may have been switched off while the code came.
                if (all.length < 2 || !choice()) return;
                // A pointer that left while the code came opens nothing, nor does it take over what is open.
                if (by === 'pointer' && (open() || !button?.matches(':hover'))) return;
                setMod(() => m);
                setOpen(by);
            },
            () => by !== 'pointer' && failed(),
        );
    };
    const close = () => {
        clearTimeout(timer);
        setOpen(null);
    };
    const hovers = (e: PointerEvent) => e.pointerType !== 'touch';
    const drop = () => {
        if (held) clearTimeout(timer);
        held = null;
    };
    const landed = () => {
        clearTimeout(lift);
        lifting = false;
    };
    // Reactions switched off while the others are shown, or a finger holds the button: there is nothing to choose, now or
    // when they are on again, and the finger's lift won't come from a button that is gone.
    createEffect(choice, (any) => {
        if (any) return;
        drop();
        landed();
        close();
    });

    return (
        <>
            <span class="button-group pill bordered" data-ui="react-group">
                <Show when={!props.closed || props.given !== null}>
                    <button
                        ref={(el: HTMLButtonElement) => (button = el)}
                        type="button"
                        class={`button ghost ${props.size} react-button`}
                        data-ui="react"
                        data-kind={props.given ?? ''}
                        aria-label={kindName(props.given ?? first())}
                        aria-pressed={props.given !== null ? 'true' : 'false'}
                        aria-busy={props.busy ? 'true' : undefined}
                        onPointerEnter={(e) => {
                            warm();
                            if (hovers(e)) later(OPEN_MS, () => show('pointer'));
                        }}
                        onPointerLeave={(e) => {
                            if (hovers(e)) later(CLOSE_MS, () => open() === 'pointer' && close());
                        }}
                        onPointerDown={(e) => {
                            landed();
                            if (e.pointerType === 'mouse') return;
                            warm();
                            held = { x: e.clientX, y: e.clientY };
                            later(HOLD_MS, () => {
                                held = null;
                                lifting = choice();
                                show('touch');
                            });
                        }}
                        onPointerMove={(e) => held && Math.hypot(e.clientX - held.x, e.clientY - held.y) > HOLD_SLACK && drop()}
                        onPointerUp={() => {
                            drop();
                            if (lifting) lift = window.setTimeout(landed, LIFT_MS);
                        }}
                        onPointerCancel={() => {
                            drop();
                            landed();
                        }}
                        onContextMenu={(e) => (held || lifting) && e.preventDefault()}
                        onFocus={warm}
                        onKeyDown={(e) => {
                            if ((e.key !== 'ArrowDown' && e.key !== 'ArrowUp') || !choice()) return;
                            e.preventDefault();
                            show('keyboard');
                        }}
                        onClick={() => {
                            if (lifting) return landed();
                            close();
                            const bar = button?.closest('.social-bar');
                            props.onReact(props.given === null ? first() : null);
                            if (!props.closed) return;
                            // One's own taken back where none may be given takes the button with it: focus stays in the bar.
                            flush();
                            if (!button?.isConnected) (bar?.querySelector<HTMLElement>('[data-ui="reactors-open"]') ?? bar?.querySelector<HTMLElement>('button, a'))?.focus();
                        }}
                    >
                        <Show when={props.given} fallback={<Icon name={first() === 'like' ? 'thumbs-up' : 'face-slightly-smiling-plus'} />}>
                            {(kind) => (
                                <span class="glyph" aria-hidden="true">
                                    {glyph(kind())}
                                </span>
                            )}
                        </Show>
                    </button>
                </Show>
                <Show when={props.count > 0}>
                    <button
                        type="button"
                        class={`button ghost ${props.size}`}
                        data-ui="reactors-open"
                        aria-haspopup="dialog"
                        aria-label={t('web.reactors.open', { count: props.count })}
                        aria-expanded={props.listing ? 'true' : 'false'}
                        onClick={() => props.onList()}
                    >
                        <Show when={props.closed && props.given === null}>
                            <Icon name="thumbs-up" />
                        </Show>
                        <span class="social-count" data-ui="react-count" aria-hidden="true">
                            {props.count}
                        </span>
                    </button>
                </Show>
            </span>
            <Show when={choice()}>
                <span class="visually-hidden">
                    <button type="button" class="button" tabindex="-1" data-ui="react-more" aria-expanded={open() ? 'true' : 'false'} onClick={() => show('keyboard')}>
                        {t('web.social.react.choose')}
                    </button>
                </span>
            </Show>
            <Show when={choice() && mod()}>
                {(m) => {
                    const Picker = m().ReactionPicker;
                    return (
                        <Picker
                            anchor={at()}
                            label={t('web.social.react.choose')}
                            open={open() !== null}
                            keyed={open() === 'keyboard'}
                            reactions={(props.kinds ?? []).map((kind) => ({ kind, name: kindName(kind), glyph: glyph(kind) }))}
                            given={props.given}
                            onPick={(kind) => {
                                close();
                                props.onReact(kind === props.given ? null : kind);
                            }}
                            onClose={() => {
                                // The lift of the finger that opened it isn't a press outside it.
                                if (lifting) return false;
                                close();
                            }}
                            onPointerEnter={(e) => hovers(e) && clearTimeout(timer)}
                            onPointerLeave={(e) => hovers(e) && later(CLOSE_MS, () => open() === 'pointer' && close())}
                        />
                    );
                }}
            </Show>
        </>
    );
}

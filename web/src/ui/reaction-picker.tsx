/**
 * The reactions to choose from, over the page beside the button that gives
 * one (social/react-button.tsx), as UNA's and NEO's: a round bar of large
 * emoji. The button decides when it opens (a pointer resting on it, a long
 * press, an arrow key) and this draws it: UI SDK's popover, held to the
 * button without being its trigger, since a press on the button gives a
 * reaction. Opened by a pointer it takes no focus; by the keyboard, or once
 * an arrow key asks for it while it is open, focus goes to the reaction given
 * or the first, and the arrows, Home and End move between them. Closing gives
 * focus back to the button if it was in the bar, and leaves it alone if not.
 * Escape, a press outside and focus leaving close it.
 *
 * `data-ui`: `react-kinds`, each reaction by its `data-kind`.
 */
import { createEffect, createSignal, For, onSettled } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Popover as Root, PopoverContent } from '@ui-sdk/solid/popover';
import './ui.css';

export type Reaction = { kind: string; name: string; glyph: string };

export function ReactionPicker(props: {
    anchor: HTMLElement;
    label: string;
    open: boolean;
    /** Opened by the keyboard (or a screen reader): focus goes in. */
    keyed: boolean;
    reactions: Reaction[];
    given: string | null;
    onPick: (kind: string) => void;
    /** Asks to close; answers false to stay (the finger that opened it is lifted). */
    onClose: () => boolean | void;
    onPointerEnter?: (e: PointerEvent) => void;
    onPointerLeave?: (e: PointerEvent) => void;
}): JSX.Element {
    let bar: HTMLDivElement | undefined;
    // A popover that is open when it is first drawn is taken as the page's own and gets no focus: it opens once drawn.
    const [drawn, setDrawn] = createSignal(false);
    onSettled(() => void setDrawn(true));
    // Focus was in the bar since it opened: only then is it the button's to have when the bar closes. Without this, UI
    // SDK takes a page with nothing focused for a bar that had focus, and Space, meant to scroll, would react.
    const [entered, setEntered] = createSignal(false);
    const buttons = () => [...(bar?.querySelectorAll('button') ?? [])];
    const stop = () => (props.reactions.some((r) => r.kind === props.given) ? props.given : props.reactions[0]?.kind);
    const chosen = () => buttons().find((b) => b.tabIndex === 0);
    // UI SDK moves focus in as it opens; a bar a pointer opened is entered here.
    createEffect(
        () => ({ open: props.open, keyed: props.keyed }),
        (now, was) => {
            if (was?.open && !was.keyed && now.open && now.keyed) chosen()?.focus({ preventScroll: true });
        },
    );
    const onKey = (e: KeyboardEvent) => {
        const all = buttons();
        const at = all.indexOf(document.activeElement as HTMLButtonElement);
        const ahead = getComputedStyle(bar!).direction === 'rtl' ? 'ArrowLeft' : 'ArrowRight';
        const back = ahead === 'ArrowLeft' ? 'ArrowRight' : 'ArrowLeft';
        const to = e.key === ahead ? at + 1 : e.key === back ? at - 1 : e.key === 'Home' ? 0 : e.key === 'End' ? -1 : null;
        if (to === null) return;
        e.preventDefault();
        all.at(to % all.length)?.focus();
    };
    return (
        <Root
            open={drawn() && props.open}
            onOpenChange={(open, details) => void (!open && props.onClose() === false && details.cancel())}
            onOpenChangeComplete={(open) => void (open || setEntered(false))}
        >
            <PopoverContent
                class="ui-popup reaction-picker"
                data-ui="react-kinds"
                aria-label={props.label}
                anchor={props.anchor}
                side="top"
                align="start"
                sideOffset={6}
                initialFocus={props.keyed ? chosen : 'none'}
                finalFocus={entered() ? () => props.anchor : 'none'}
                onPointerEnter={(e: PointerEvent) => props.onPointerEnter?.(e)}
                onPointerLeave={(e: PointerEvent) => props.onPointerLeave?.(e)}
            >
                <div class="reaction-picker-bar" role="toolbar" aria-label={props.label} ref={(el: HTMLDivElement) => (bar = el)} onKeyDown={onKey} onFocusIn={() => setEntered(true)}>
                    <For each={props.reactions}>
                        {(r) => (
                            <button
                                type="button"
                                class="button ghost icon"
                                data-kind={r.kind}
                                tabindex={stop() === r.kind ? 0 : -1}
                                aria-pressed={props.given === r.kind ? 'true' : 'false'}
                                aria-label={r.name}
                                title={r.name}
                                onClick={() => props.onPick(r.kind)}
                            >
                                <span aria-hidden="true">{r.glyph}</span>
                            </button>
                        )}
                    </For>
                </div>
            </PopoverContent>
        </Root>
    );
}

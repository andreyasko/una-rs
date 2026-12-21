/**
 * The reactions to choose from, over the page beside the button that gives
 * one (social/react-button.tsx), as UNA's and NEO's: a round bar of large
 * emoji. The button decides when it opens (a pointer resting on it, a long
 * press, an arrow key) and this draws it: UI SDK's popover, held to the
 * button without being its trigger, since a press on the button gives a
 * reaction. Opened by a pointer it takes no focus; by the keyboard, focus
 * goes to the reaction given or the first, the arrows, Home and End move
 * between them, and closing gives it back to the button. Escape, a press
 * outside and focus leaving close it.
 *
 * `data-ui`: `react-kinds`, each reaction by its `data-kind`.
 */
import { createSignal, For, onSettled } from 'solid-js';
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
    const buttons = () => [...(bar?.querySelectorAll('button') ?? [])];
    const stop = () => (props.reactions.some((r) => r.kind === props.given) ? props.given : props.reactions[0]?.kind);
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
        <Root open={drawn() && props.open} onOpenChange={(open, details) => void (!open && props.onClose() === false && details.cancel())}>
            <PopoverContent
                class="ui-popup reaction-picker"
                data-ui="react-kinds"
                aria-label={props.label}
                anchor={props.anchor}
                side="top"
                align="start"
                sideOffset={6}
                initialFocus={props.keyed ? () => buttons().find((b) => b.tabIndex === 0) : 'none'}
                finalFocus={() => props.anchor}
                onPointerEnter={(e: PointerEvent) => props.onPointerEnter?.(e)}
                onPointerLeave={(e: PointerEvent) => props.onPointerLeave?.(e)}
            >
                <div class="reaction-picker-bar" role="toolbar" aria-label={props.label} ref={(el: HTMLDivElement) => (bar = el)} onKeyDown={onKey}>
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

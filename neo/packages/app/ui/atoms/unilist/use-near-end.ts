import { useCallback, useEffect, useRef } from 'react'

/** How close to the page's end, in screen heights, the next page starts loading. */
const NEAR_END_SCREENS = 1.5

function nearPageEnd(): boolean {
    const doc = document.documentElement
    const below = doc.scrollHeight - (window.scrollY + window.innerHeight)
    return below < window.innerHeight * NEAR_END_SCREENS
}

/**
 * Virtuoso's `endReached` for a list the window scrolls. Virtuoso pre-renders
 * far below the screen (`increaseViewportBy`), so on a short first page it
 * reports the end as soon as the last row is drawn, and a list would fetch
 * page after page before anyone scrolls. This passes `endReached` on only
 * when the page's end is near the screen; otherwise it waits for a scroll
 * that brings it near. A list with its own scroller keeps Virtuoso's call.
 */
export function useNearEnd(onEndReached: ((index: number) => void) | undefined, windowScroll: boolean) {
    const latest = useRef(onEndReached)
    const waiting = useRef<{ index: number; listener: () => void } | null>(null)
    useEffect(() => {
        latest.current = onEndReached
    }, [onEndReached])

    const stopWaiting = useCallback(() => {
        if (!waiting.current) return
        window.removeEventListener('scroll', waiting.current.listener)
        window.removeEventListener('resize', waiting.current.listener)
        waiting.current = null
    }, [])
    useEffect(() => stopWaiting, [stopWaiting])

    const endReached = useCallback(
        (index: number) => {
            stopWaiting()
            if (nearPageEnd()) {
                latest.current?.(index)
                return
            }
            const listener = () => {
                if (!nearPageEnd()) return
                stopWaiting()
                latest.current?.(index)
            }
            waiting.current = { index, listener }
            window.addEventListener('scroll', listener, { passive: true })
            window.addEventListener('resize', listener, { passive: true })
        },
        [stopWaiting]
    )

    if (!onEndReached) return undefined
    return windowScroll ? endReached : onEndReached
}

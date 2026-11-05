import { useEffect, useState } from 'react';
import { AccessibilityInfo } from 'react-native';

/**
 * The system "reduce motion" setting (iOS, Android, and `prefers-reduced-motion`
 * on web through react-native-web), kept current while it changes. A failed or
 * missing lookup counts as off.
 */
export function useReducedMotion(): boolean {
    const [reduced, setReduced] = useState(false);
    useEffect(() => {
        let live = true;
        AccessibilityInfo.isReduceMotionEnabled?.()
            .then((on) => {
                if (live) setReduced(!!on);
            })
            .catch(() => {});
        const subscription = AccessibilityInfo.addEventListener?.('reduceMotionChanged', (on: boolean) => setReduced(!!on));
        return () => {
            live = false;
            subscription?.remove?.();
        };
    }, []);
    return reduced;
}

/** Calls `back` when the device's connection comes back (`online.web.ts` on web). */
import NetInfo from '@react-native-community/netinfo';

export function onConnectionBack(back: () => void): () => void {
    let connected: boolean | null = null;
    return NetInfo.addEventListener((state) => {
        const now = state.isConnected !== false;
        if (now && connected === false) back();
        connected = now;
    });
}

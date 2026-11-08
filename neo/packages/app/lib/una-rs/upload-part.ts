/**
 * Native: the app's `fetch` is Expo's (`expo/fetch`), which reads a form part
 * through `bytes()` and refuses React Native's `{ uri, name, type }` parts
 * ("Unsupported FormDataPart implementation"). The part reads the picked file
 * with expo-file-system when the form is sent.
 */
import { File } from 'expo-file-system';
import type { UploadPart } from './upload-part.types';

export const uploadPart: UploadPart = async (asset, name) => {
    const file = new File(asset.uri);
    return { name, type: asset.mimeType || 'application/octet-stream', bytes: () => file.bytes() } as unknown as Blob;
};

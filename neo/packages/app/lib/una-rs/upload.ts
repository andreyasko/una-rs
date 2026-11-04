/**
 * Uploads to una-rs (`POST /api/v1/uploads`, multipart field `file`). An upload
 * belongs to the viewer until something claims it (a post's media, a profile's
 * avatar) and expires if nothing does.
 */
import { Platform } from 'react-native';
import type { Schema } from 'una-rs-client';
import { base, csrfToken } from './http';
import { authHeaders } from './session';

export type Upload = { media: Schema<'Media'> } | { code: string };

/** A picked image, video or document: what the image and document pickers both return. */
export type PickedFile = {
    uri: string;
    fileName?: string | null;
    name?: string | null;
    mimeType?: string | null;
    file?: File | null;
};

/** Sends one picked image or file; resolves with the stored media or the problem's code. */
export async function uploadAsset(asset: PickedFile): Promise<Upload> {
    const name = asset.fileName || asset.name || 'upload';
    const form = new FormData();
    if (Platform.OS === 'web') {
        const blob = asset.file ?? (await (await fetch(asset.uri)).blob());
        form.append('file', blob, name);
    } else {
        // React Native's FormData reads the file from its URI.
        form.append('file', { uri: asset.uri, name, type: asset.mimeType || 'application/octet-stream' } as unknown as Blob);
    }
    const headers: Record<string, string> = { accept: 'application/json', ...(await authHeaders()) };
    const csrf = csrfToken();
    if (csrf) headers['x-csrf-token'] = csrf;
    try {
        const response = await fetch(base() + '/api/v1/uploads', { method: 'POST', body: form, headers, credentials: 'include' });
        const body = await response.json().catch(() => null);
        if (response.status === 201 && body) return { media: body as Schema<'Media'> };
        return { code: body?.code ?? (response.status === 413 ? 'too_large' : 'upload_failed') };
    } catch {
        return { code: 'upload_failed' };
    }
}

/** English for upload problems; NEO translates it like any string. */
export const UPLOAD_MESSAGES: Record<string, string> = {
    too_large: 'This file is too large.',
    unsupported_type: 'This kind of file isn\'t supported.',
    rate_limited: 'You\'ve reached your upload limit for now.',
    permission_denied: 'You can\'t upload files.',
    upload_failed: 'The upload failed. Try again.',
};

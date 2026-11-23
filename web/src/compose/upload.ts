/**
 * An upload to una-rs, `POST /api/v1/uploads` (multipart field `file`), with
 * its progress. `fetch` can't say how much of a body has gone, so this is an
 * XMLHttpRequest; it goes to this origin's API and nowhere else (the path is
 * fixed here, and the page's CSP holds `connect-src` to the origin), with
 * the session's cookie and its CSRF token as every write carries them.
 *
 * Uploads carry no Idempotency-Key (una-rs keeps none for multipart), so one
 * that failed isn't sent again by itself: the composer offers Try again. One
 * sent twice leaves an upload nobody attached, which una-rs deletes after
 * the site's time limit.
 */
import { csrf, PREFIX, Problem, type FieldError, type Schemas } from '../app/api';

export type Media = Schemas['Media'];

export type Upload = {
    /** Resolves with the stored file; rejects with a `Problem` (`network` when nothing answered, `aborted` when stopped). */
    done: Promise<Media>;
    abort: () => void;
};

export function upload(file: File, onProgress: (fraction: number) => void): Upload {
    const xhr = new XMLHttpRequest();
    const done = new Promise<Media>((resolve, reject) => {
        xhr.open('POST', `${PREFIX}/uploads`);
        xhr.responseType = 'text';
        xhr.setRequestHeader('accept', 'application/json');
        const token = csrf();
        if (token) xhr.setRequestHeader('x-csrf-token', token);
        xhr.upload.onprogress = (e) => {
            if (e.lengthComputable && e.total > 0) onProgress(Math.min(1, e.loaded / e.total));
        };
        xhr.onload = () => {
            let body: { code?: string; errors?: FieldError[] } & Partial<Media> = {};
            try {
                body = JSON.parse(xhr.responseText || '{}');
            } catch {
                // Not JSON: a proxy's own page. The status says enough.
            }
            if (xhr.status >= 200 && xhr.status < 300 && typeof body.id === 'string') resolve(body as Media);
            // A body cut off by a proxy's limit answers 413 with no problem document.
            else reject(new Problem(xhr.status, body.code ?? (xhr.status === 413 ? 'too_large' : 'internal'), body.errors ?? []));
        };
        xhr.onerror = () => reject(new Problem(0, 'network'));
        xhr.onabort = () => reject(new Problem(0, 'aborted', [], true));
        const form = new FormData();
        form.append('file', file, file.name);
        xhr.send(form);
    });
    return { done, abort: () => xhr.abort() };
}

/**
 * The member's writes on items and comments, and the reads they need: one
 * place that names una-rs's routes for them. Every write goes through
 * `send` (app/send.ts): an Idempotency-Key made once for the press, the CSRF
 * token, and the retries, so a write whose answer was lost isn't made twice.
 */
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
import type { Summary } from './state';

export type Activity = Schemas['Activity'];
export type Item = Schemas['Item'];
export type Comment = Schemas['Comment'];
export type CommentPage = Schemas['Page_Comment'];
export type ItemViewer = Schemas['ItemViewer'];
export type ReportReason = Schemas['ReportReason'];
export type LinkPreview = Schemas['LinkPreview'];
export type Media = Schemas['Media'];
export type Profile = Schemas['Profile'];

/** The reasons a report may give, in the order una-rs lists them (`ReportReason`); worded as `web.report.reason.<reason>`. */
export const REPORT_REASONS: ReportReason[] = ['spam', 'abuse', 'harassment', 'sexual', 'violence', 'illegal', 'misinformation', 'other'];

/** Where each kind's items are written: `DELETE {base}/{id}`. */
const BASES: Record<string, string> = {
    feed_post: '/feed-posts',
    post: '/posts',
    discussion: '/discussions',
    photo: '/photos',
    video: '/videos',
    file: '/files',
    album: '/albums',
    event: '/events',
};
/** Whether this app knows how to delete an item of `kind`. */
export const deletable = (kind: string) => Object.hasOwn(BASES, kind);

const id = encodeURIComponent;

let kinds: Promise<string[]> | null = null;
/** The reaction kinds this site offers, in its order; the first is what a plain press gives. Asked once. */
export function reactionKinds(): Promise<string[]> {
    kinds ??= get<string[]>('/reactions').catch((e) => {
        kinds = null;
        throw e;
    });
    return kinds;
}

export const summary = (content: string) => get<Summary>(`/content/${id(content)}/social`);

export const setReaction = (content: string, kind: string | null) =>
    kind === null ? send('DELETE', `/content/${id(content)}/reaction`) : send('PUT', `/content/${id(content)}/reaction`, { kind });
export const setVote = (content: string, value: number | null) =>
    value === null ? send('DELETE', `/content/${id(content)}/vote`) : send('PUT', `/content/${id(content)}/vote`, { value });
export const setFavorite = (content: string, on: boolean) => send(on ? 'PUT' : 'DELETE', `/content/${id(content)}/favorite`);
export const report = (content: string, reason: ReportReason, note: string) => send('POST', `/content/${id(content)}/report`, note ? { reason, note } : { reason });
/** What else may be reported (`reportSubject`): a person or an organization, a group, a message. */
export type Subject = { type: 'profile' | 'group' | 'message'; id: string };
export const reportSubject = (subject: Subject, reason: ReportReason, note: string) =>
    send('POST', '/reports', { subject_type: subject.type, subject_id: subject.id, reason, ...(note ? { note } : {}) });

/** Reposts an activity's item as the acting profile; done twice, una-rs answers the repost there is. */
export const repost = (activity: string) => send<Activity>('POST', `/activities/${id(activity)}/repost`);
/** Undoes a repost, by the repost's own activity. */
export const unrepost = (repostActivity: string) => send('DELETE', `/activities/${id(repostActivity)}`);

/** An item's own route: read with `GET`, deleted with `DELETE`. */
export const itemUrl = (kind: string, item: string) => `${BASES[kind]}/${id(item)}`;
export const deleteItem = (kind: string, item: string) => send('DELETE', itemUrl(kind, item));
export const editFeedPost = (item: string, body_html: string) => send<Activity>('PATCH', `/feed-posts/${id(item)}`, { body_html });

export const comments = (target: string, cursor: string | null) => get<CommentPage>(`/content/${id(target)}/comments${cursor ? `?cursor=${id(cursor)}` : ''}`);
export const replies = (comment: string, cursor: string | null) => get<CommentPage>(`/comments/${id(comment)}/replies${cursor ? `?cursor=${id(cursor)}` : ''}`);
export const createComment = (target: string, body: string, parent: string | null) => send<Comment>('POST', `/content/${id(target)}/comments`, { body, parent_id: parent });
export const editComment = (comment: string, body: string) => send<Comment>('PATCH', `/comments/${id(comment)}`, { body });
export const deleteComment = (comment: string) => send('DELETE', `/comments/${id(comment)}`);

export type Poll = Schemas['Poll'];
export const poll = (pollId: string) => get<Poll>(`/polls/${id(pollId)}`);
/** A vote, counted once and for good: the answer is the poll with it counted. */
export const votePoll = (pollId: string, option: string) => send<Poll>('PUT', `/polls/${id(pollId)}/vote`, { option_id: option });
export const deletePoll = (pollId: string) => send('DELETE', `/polls/${id(pollId)}`);

export type ReactedBy = Schemas['ReactedBy'];
export type ReactedPage = Schemas['Page_ReactedBy'];
/** Who reacted to `content`, newest first, a page at a time; of one kind when `kind` is given. */
export const reactedBy = (content: string, kind: string | null, cursor: string | null) => {
    const query = new URLSearchParams();
    if (kind) query.set('kind', kind);
    if (cursor) query.set('cursor', cursor);
    const rest = query.toString();
    return get<ReactedPage>(`/content/${id(content)}/reactions${rest ? `?${rest}` : ''}`);
};

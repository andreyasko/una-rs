/**
 * The `agents.chat` block: a conversation with one of the site's agents.
 * The agent's answer streams in as it's written; the latest conversation
 * comes back when the page is opened again.
 */
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { InputMulti, NeoButton } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { Icon } from 'app/ui/atoms/icon';
import { lazyComponent } from 'app/lib/lazy-component';
import { rs, type BlockData } from 'app/lib/una-rs/client';
import { streamPost } from 'app/lib/una-rs/stream';
import { useCatalog } from 'app/lib/una-rs/use-catalog';

const Markdown = lazyComponent(() => import('app/ui/atoms/markdown'), { name: 'Markdown' });

type Message = { role: 'user' | 'assistant'; text: string };

export function AgentChat({ data: agent }: { data: BlockData['agents.chat'] }) {
    const { t } = useTranslation();
    const messages = useCatalog();
    const [thread, setThread] = useState<string | null>(null);
    const [items, setItems] = useState<Message[]>([]);
    const [draft, setDraft] = useState('');
    const [busy, setBusy] = useState(false);
    const [tool, setTool] = useState('');
    const [error, setError] = useState('');
    const abort = useRef<AbortController | null>(null);

    // The latest conversation, so a page opened again carries on.
    useEffect(() => {
        let gone = false;
        void (async () => {
            const { data: threads } = await rs().GET('/api/v1/agents/{id}/threads', { params: { path: { id: agent.id }, query: { limit: 1 } } });
            const latest = threads?.items[0];
            if (!latest || gone) return;
            const { data: view } = await rs().GET('/api/v1/agents/{id}/threads/{thread}', { params: { path: { id: agent.id, thread: latest.id } } });
            if (!view || gone) return;
            setThread(view.id);
            setItems(view.messages.map((m) => ({ role: m.role === 'user' ? 'user' : 'assistant', text: m.text })));
        })();
        return () => {
            gone = true;
            abort.current?.abort();
        };
    }, [agent.id]);

    const send = async () => {
        const message = draft.trim();
        if (!message || busy) return;
        setDraft('');
        setError('');
        setBusy(true);
        setItems((all) => [...all, { role: 'user', text: message }, { role: 'assistant', text: '' }]);
        abort.current = new AbortController();
        const append = (piece: string) =>
            setItems((all) => {
                const last = all[all.length - 1];
                return last?.role === 'assistant' ? [...all.slice(0, -1), { ...last, text: last.text + piece }] : all;
            });
        try {
            const result = await streamPost(
                `/api/v1/agents/${agent.id}/chat`,
                { message, thread_id: thread },
                (event) => {
                    if (event.type === 'RUN_STARTED' && event.threadId) setThread(String(event.threadId));
                    else if (event.type === 'TEXT_MESSAGE_CONTENT') {
                        setTool('');
                        append(String(event.delta ?? ''));
                    } else if (event.type === 'CUSTOM' && event.name === 'tool') setTool(String(event.value ?? ''));
                    else if (event.type === 'RUN_ERROR') setError(messages['problem.agent_failed'] ?? t('The agent couldn’t answer. Try again later.'));
                },
                abort.current.signal,
            );
            if (result.status !== 200) {
                const code = (result.body as { code?: string } | null)?.code;
                setError(
                    result.status === 429
                        ? t('You’ve sent a lot of messages. Try again later.')
                        : code === 'thread_full'
                            ? (messages['problem.thread_full'] ?? t('This conversation is as long as it can get. Start a new one.'))
                            : t('That didn’t go through. Try again.'),
                );
                setItems((all) => all.slice(0, -1));
            }
        } catch {
            setError(t('That didn’t go through. Try again.'));
        } finally {
            setBusy(false);
            setTool('');
            // An answer that never came leaves no empty bubble.
            setItems((all) => (all[all.length - 1]?.role === 'assistant' && !all[all.length - 1]?.text ? all.slice(0, -1) : all));
        }
    };

    const restart = () => {
        setThread(null);
        setItems([]);
        setError('');
    };

    return (
        <View className="gap-4">
            <Row className="items-center justify-between gap-3">
                <View className="min-w-0 flex-1">
                    <Text className="text-lg font-semibold text-foreground">{agent.name}</Text>
                    {!!agent.description && <Text className="text-sm text-muted-foreground">{agent.description}</Text>}
                </View>
                {items.length > 0 && <NeoButton style="bordered" controlSize="small" label={t('New conversation')} onPress={restart} disabled={busy} />}
            </Row>
            <View className="gap-3">
                {items.map((m, i) =>
                    m.role === 'user' ? (
                        <View key={i} className="max-w-[85%] self-end rounded-2xl bg-accent px-4 py-2">
                            <Text className="text-base text-accent-foreground">{m.text}</Text>
                        </View>
                    ) : (
                        <View key={i} className="max-w-[95%] self-start rounded-2xl bg-bubble px-4 py-2">
                            {m.text ? <Markdown data={m.text} /> : <Text className="text-sm text-muted-foreground">{tool ? t('Working…') : t('Thinking…')}</Text>}
                        </View>
                    ),
                )}
            </View>
            {!!error && <Text role="alert" className="text-sm text-destructive-text">{error}</Text>}
            <Row className="items-end gap-2 rounded-2xl bg-card p-2 shadow-card-outline dark:shadow-card-outline-deep">
                <View className="flex-1">
                    <InputMulti
                        value={draft}
                        onChangeText={setDraft}
                        placeholder={t('Message {{name}}', { name: agent.name })}
                        accessibilityLabel={t('Message {{name}}', { name: agent.name })}
                        maxLength={agent.max_input_chars}
                        style={{ minHeight: 22 * 2 + 18 }}
                    />
                </View>
                <NeoButton
                    style="borderedProminent"
                    controlSize="regular"
                    borderShape="circle"
                    image={<Icon icon="ArrowUp" size={18} />}
                    accessibilityLabel={t('Send')}
                    loading={busy}
                    disabled={busy || !draft.trim()}
                    onPress={() => void send()}
                />
            </Row>
        </View>
    );
}

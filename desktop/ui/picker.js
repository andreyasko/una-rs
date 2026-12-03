// The app's own page (docs/desktop.md, "Reaching a server"): where the server is chosen. Its words are here in
// English and Russian, by the system's language; the server's pages are worded by the server.
const WORDS = {
    ru: {
        title: 'Выберите сервер',
        help: 'Адрес сайта una-rs, как вы набрали бы его в браузере.',
        label: 'Адрес сервера',
        error: 'Это не веб-адрес. Попробуйте, например, https://example.com.',
        open: 'Открыть',
    },
};

const lang = (navigator.languages ?? [navigator.language]).map((l) => l.slice(0, 2)).find((l) => l === 'ru' || l === 'en') ?? 'en';
if (WORDS[lang]) {
    document.documentElement.lang = lang;
    for (const el of document.querySelectorAll('[data-word]')) el.textContent = WORDS[lang][el.dataset.word] ?? el.textContent;
}

const invoke = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args);
const input = document.getElementById('url');
const error = document.getElementById('error');

invoke('server').then((origin) => {
    if (origin) input.value = origin;
});

document.getElementById('form').addEventListener('submit', async (e) => {
    e.preventDefault();
    error.hidden = true;
    input.removeAttribute('aria-invalid');
    try {
        await invoke('set_server', { url: input.value });
    } catch {
        error.hidden = false;
        input.setAttribute('aria-invalid', 'true');
        input.focus();
    }
});
input.focus();

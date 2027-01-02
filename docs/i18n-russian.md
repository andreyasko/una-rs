# The Russian catalog

The server ships a Russian message for every built-in English key: a `ru.json` beside each `en.json` (`crates/*/i18n/`, `modules/*/i18n/`; `photos.ru.json`, `videos.ru.json` and `files.ru.json` in `modules/files/i18n/`). `bin/una/tests/russian.rs` fails for an English key without a Russian message, for a Russian message that is the English one and isn't listed there as meant to be, and for an English plural that isn't a plural in Russian. The server refuses to start with a Russian plural that lacks one of `one`, `few`, `many`, `other`.

This is the reference for whoever writes the next Russian key. The wording started from UNA's Russian pack (`modules/boonex/russian/data/langs/*/ru.xml`), so that the two products read the same; where it departs from the pack is listed at the end.

## Address and typography

- The reader is «вы», lower case, in every position but the start of a sentence.
- «ё» is written wherever the word has it: «ещё», «истёк», «решённым».
- Quotes are «…». A dash has a space on each side ( — ). «и т. п.» with a space.
- No capitals inside a title: «Правила пользования», «Политика конфиденциальности».
- A sentence ends with a full stop; a label, a title, a button and a push title don't.
- A button or a menu action is an infinitive («Войти», «Создать группу», «Редактировать профиль»). A page or block title is a noun («Вход», «Регистрация», «Настройки»). A field label addressed to the person is an imperative («Придумайте пароль»).
- Emails greet with «Здравствуйте!», or «Здравствуйте, {name}!» where the name is known.
- «email» is not translated in labels and in «по email». In a sentence «на почту» is fine. An email as a thing received is «письмо».
- Errors (`problem.*`) are whole sentences without «пожалуйста»: «нельзя» or «Вы не можете…» for what is refused, an imperative for what to do next.
- Keep every `{argument}` and every line break of the English. In an email body a paragraph that is only `{link}` becomes the button.

## Arguments are inserted as they are

A name can't be declined, so `{actor}`, `{title}`, `{site}`, `{role}`, `{name}` and `{inviter}` stand in the nominative: at the start, after a colon or a dash, or as the name beside a generic noun («на сайте {site}», «роль «{role}»», «в группу «{title}»»).

The exception is deliberate. `form.identity.notice.terms` and `form.identity.notice.privacy` are used only inside «…вы соглашаетесь с {terms} и {privacy}», so those two keys are worded in the instrumental: «Правилами пользования», «Политикой конфиденциальности».

## Notification sentences

una-rs doesn't know a person's gender, and `{actor}` may be «Анна и ещё 2 человека». So no past-tense verb stands with `{actor}`, and no verb that agrees with it in number.

1. Something done to the reader's content (email subject, digest line, push body): `{actor}: <noun phrase> — {title}`. «{actor}: новый комментарий — {title}», «{actor}: новая реакция — {title}», «{actor}: вас упомянули — {title}».
2. Where `{title}` is always a name (a group, a discussion), it stands beside its noun in quotes: «{actor}: приглашение в группу «{title}»», «{actor}: новый ответ в обсуждении «{title}»».
3. A state, with no verb: «{actor} теперь в ваших подписчиках», «{actor} теперь на сайте {site} — по вашему приглашению».
4. An answer to the reader's request: «{actor}: ваш запрос на добавление в друзья принят». Without an actor: «Вы приняты в группу «{title}»», «Ваш запрос на присоединение к группе одобрен».
5. An email body is the subject's sentence with «на сайте {site}», in the English body's paragraphs: `Здравствуйте!\n\n{actor}: новый комментарий на сайте {site} — «{title}».\n\n{link}`. At the end of a sentence `{title}` is in quotes; at the end of a subject or a push it isn't.
6. The name of a kind of notification in the settings («Someone …»): «Кто-то» and the present tense. «Кто-то комментирует ваш контент», «Кто-то упоминает вас».
7. One person, never several (an invitation to the site, a private message): the present tense. «{inviter} приглашает вас на сайт {site}», «{actor} пишет вам на сайте {site}».
8. Impersonal where English has "sent", "asked": «Отправлен файл», «Получен запрос на сброс пароля», «Вам назначена роль «{role}»».
9. "And N more": «{actor} и ещё один человек», «{actor} и ещё {others, plural, one {# человек} few {# человека} many {# человек} other {# человека}}».

## Plurals

Every message whose English has a plural has `one`, `few`, `many` and `other` in Russian; `other` is the form for fractions, the genitive singular. The case after the number is the one the sentence asks for:

- «{# новое уведомление} {# новых уведомления} {# новых уведомлений} {# нового уведомления}»
- «в {# переписке} {# переписках} {# переписках} {# переписки}»
- «действует {# день} {# дня} {# дней} {# дня}»

Where English has a bare number and Russian needs a form, the Russian message has a plural on that argument (`notify.email.digest.more`). An argument that may not be a number (`{count}` in `messages.notification.message.email.body` can be `99+`) stays bare, after a colon.

## Glossary

| English | Russian |
|---|---|
| feed, timeline | лента (never «хроника») |
| post in the feed | запись |
| post (Posts module) | публикация |
| message | сообщение: a private message, or one in a thread |
| thread | ветка |
| channel (of threads) | канал |
| update (a short post to the feed) | статус |
| untitled content | публикация без названия |
| content | контент |
| featured | рекомендуемые (never «продвинутые») |
| hot, popular | популярное |
| explore | интересное |
| home | главная |
| dashboard | панель |
| about (the site) | о нас |
| trends, updates | тренды, обновления |
| sign up | «Регистрация» (title), «Зарегистрироваться» (action) |
| join (a group, the community) | присоединиться |
| log in | «Вход» (title), «Войти» (action, the menu item too) |
| sign out | выйти |
| follow | подписаться, подписан на (never «следить за») |
| follower, followers | подписчик, подписчики |
| friend, friends | друг, друзья |
| friend request | запрос на добавление в друзья; push title «Запрос в друзья» |
| join request | запрос на присоединение к группе; push title «Запрос на присоединение» |
| group | группа; its kinds «Открытая», «Закрытая», «Секретная» |
| member of a group | участник |
| member of the site | пользователь |
| space | пространство (never «контекст») |
| event | событие; going «Придут»; capacity «Количество мест» |
| discussion | обсуждение; topic «Тема» |
| lock (a discussion) | закрыть: «закрыто для новых ответов» |
| resolved | решённое: «Можно отметить решённым» |
| conversation | переписка between people, диалог with an assistant |
| comment, reply, reaction, mention, repost | комментарий, ответ, реакция, упоминание, репост |
| block (a profile), suspended (an account) | заблокировать, заблокирован |
| report | пожаловаться |
| pin, unpin | закрепить, открепить |
| profile, account | профиль, аккаунт |
| person, people | человек, люди (never «персона») |
| organization | организация |
| name (display name) | имя; on registration «Ваше имя» (never «Имя пользователя») |
| username, handle | никнейм |
| profile picture | аватар |
| cover, header image | обложка |
| pictures of an album | изображения |
| photo, video, file | фото, видео, файл |
| attachments | вложения |
| title | заголовок (of a text), название (of an album, a group, an event) |
| summary | краткое описание |
| category | категория |
| draft, published, scheduled, hidden | черновик, опубликовано, запланировано, скрыто |
| notification | уведомление |
| activity | активность |
| invitation, invite | приглашение, пригласить |
| request for an invitation | запрос приглашения на сайт |
| approved | одобрен (never «разрешение» for an approval) |
| role, administrator, moderator | роль, администратор, модератор |
| free trial | пробный период |
| for good (a role, a price) | бессрочно (навсегда only for deleting) |
| charge, payment | платёж; «платёж не прошёл» |
| the site's staff, to a buyer | администрация сайта |
| Terms of Service | правила пользования |
| Privacy Policy | политика конфиденциальности |
| session (a sign-in) | сеанс |
| two-factor authentication | двухфакторная аутентификация |
| language | язык |
| storage | хранилище |
| agent, assistant, provider | агент, ассистент, провайдер |
| Studio | Студия |

Audiences are a question with answers in the nominative: «Кто видит профиль», «Кто может мне писать», «Кто может присоединиться», «Кто может публиковать». The answers: «Все», «Пользователи», «Подписчики», «Друзья», «Только я», «Никто»; in a group «Участники», «Администраторы», «Участники группы».

## Where this differs from UNA's Russian pack

Of the 730 messages, 411 are UNA's Russian for the same English, word for word. The messages below have English that UNA's pack also words, and say something else. "UNA's Russian" is what the pack has for that English in the corresponding place, or every wording it has where no place corresponds. The last four interface rows use one of the pack's own wordings for the English, but not the one the pack uses in that place.

Not listed: the three `Email` labels (`form.identity.email`, `menu.settings.email`, `notify.channel.email`), which are «Email» in UNA's own account forms too, though the pack has «Почта» and «Эл. адрес» elsewhere.

### Interface strings (54)

| Key | English | UNA's Russian | Ours |
|---|---|---|---|
| `graph.notification.friend_requested.push.title` | Friend request | Запрос на добавление в друзья | Запрос в друзья |
| `form.identity.contactable_by` | Who can contact me | Писать мне могут | Кто может мне писать |
| `form.identity.new_profile.kind.person` | Person | Персона | Человек |
| `form.identity.notice.privacy` | Privacy Policy | Политика конфиденциальности | Политикой конфиденциальности |
| `form.identity.notice.terms` | Terms of Service | Правила пользования | Правилами пользования |
| `form.identity.password.new_password` | Create a password | Создать пароль | Придумайте пароль |
| `form.identity.register.display_name` | Account name | Имя пользователя | Ваше имя |
| `form.identity.register.password` | Create a password | Создать пароль | Придумайте пароль |
| `form.identity.visible_to` | Visible to | Доступен для | Кто видит профиль |
| `mail.action.open` | Open | Открыта (a status; the pack has no button «Open») | Открыть |
| `notify.group.context` | Activity in spaces (groups, events, etc.) you follow | Активность, относящаяся к контекстам (группам, событиям и тп), за которыми Вы следите | Активность в пространствах (группах, событиях и т. п.), на которые вы подписаны |
| `notify.group.personal` | Activity related to you | Активность, относящаяся к вам | Активность, связанная с вами |
| `notify.settings.emails` | Emails | Электронные адреса | Письма |
| `reaction.wow` | Wow | Вау! | Вау |
| `social.notification.mentioned.label` | Someone mentions you | Кто-то упомянул о Вас | Кто-то упоминает вас |
| `form.albums.media_ids` | Pictures | Картинки | Изображения |
| `form.discussions.resolvable` | Resolvable | Решаемый | Можно отметить решённым |
| `form.events.cover_media_id` | Cover Picture | Картинка обложки | Обложка |
| `menu.new_file` | New file | Добавить файл | Добавить файлы |
| `page.edit_file` | Edit file | Редактирование файла | Редактировать файл |
| `page.new_file` | Upload Files | Загрузка файлов | Загрузить файлы |
| `form.groups.join_policy.approval` | Approval required to join | Для присоединения требуется разрешение | После одобрения запроса |
| `form.groups.join_policy.open` | Anyone | Всех | Все |
| `form.groups.post_policy` | Who can post | Оставлять сообщения в профиле могут | Кто может публиковать |
| `form.groups.visibility` | Visible to | Доступена для | Тип группы |
| `form.groups.visibility.help` | Closed - anyone can find the group and see who's in it, only members can see posts. Secret - only members can find the group and see posts. | Закрытая - все могут найти группу и видеть кто в ней состоит, только участники могут видеть сообщения. Секретная - только участники могут найти группу и видеть сообщения. | Закрытая — все могут найти группу и видеть, кто в ней состоит, но только участники могут видеть публикации. Секретная — только участники могут найти группу и видеть публикации. |
| `form.groups.visibility.public` | Public | Все | Открытая |
| `groups.notification.join_requested.push.title` | Join request | запрос на присоединение к группе | Запрос на присоединение |
| `page.feed_post` | Post | Публикация; a post in the feed is «сообщение» in the pack | Запись |
| `block.featured_events` | Featured Events | Продвинутые события | Рекомендуемые события |
| `block.featured_groups` | Featured Groups | Продвинутые группы | Рекомендуемые группы |
| `block.featured_people` | Featured People | Продвинутые пользователи | Рекомендуемые пользователи |
| `block.featured_posts` | Featured Posts | Продвинутые публикации | Рекомендуемые публикации |
| `block.hot_feed` | Hot Feed | Хроника 'горячих' новостей | Популярное в ленте |
| `block.public_feed` | Public Feed | Общая хроника новостей | Общая лента |
| `block.results` | Results | результаты | Результаты |
| `block.settings_email` | Email Settings | Настройки email-а | Настройки email |
| `form.cover_media_id` | Header Image | Изображение заголовка | Обложка |
| `form.status.scheduled` | Scheduled | Запланированно | Запланировано |
| `form.summary` | Summary | Сводка | Краткое описание |
| `menu.explore` | Explore | Открытия | Интересное |
| `menu.sign_up` | Sign up | Присоединиться | Регистрация |
| `page.description` | {site_title} is an online community where people share, discuss and stay in touch with others who care about the same things. | {site_title} — онлайн-сообщество, где люди делятся новостями, обсуждают и общаются с теми, кому интересно то же самое. | {site_title} — онлайн-сообщество, где люди делятся новостями, обсуждают их и общаются с теми, кому интересно то же самое. |
| `page.edit_discussion` | Edit discussion | Редактирование обсуждения | Редактировать обсуждение |
| `page.explore` | Explore | Открытия | Интересное |
| `page.sign_up` | Sign up | Присоединиться | Регистрация |
| `form.fields.join_confirmation` | Approval required to join | Для присоединения требуется разрешение | Для присоединения нужно одобрение |
| `list.bx_organizations_cats.4` | Cause | Дело | Общественная инициатива |
| `list.bx_organizations_cats.16` | Government | Правительство | Государственная организация |
| `list.bx_organizations_cats.34` | University | Преподавание | Университет |
| `menu.home` | Home | Домой | Главная |
| `menu.sign_in` | Sign in | Вход | Войти |
| `form.albums.title` | Caption | Заголовок | Название |
| `list.bx_organizations_cats.7` | Community | Общество | Сообщество |

### Country names (44)

| Key | English | UNA's Russian | Ours |
|---|---|---|---|
| `list.Country.AQ` | Antarctica | Антарктика | Антарктида |
| `list.Country.BV` | Bouvet Island | Буве о-в | Остров Буве |
| `list.Country.VG` | British Virgin Islands | Британские Виргинские о-ва | Британские Виргинские острова |
| `list.Country.KY` | Cayman Islands | Каймановы о-ва | Каймановы острова |
| `list.Country.CF` | Central African Republic | Центральноафриканская республика | Центральноафриканская Республика |
| `list.Country.CX` | Christmas Island | Рождества о-ва | Остров Рождества |
| `list.Country.CC` | Cocos (Keeling) Islands | Кокосовы (Килинг) о-ва | Кокосовые (Килинг) острова |
| `list.Country.KM` | Comoros | Коморские о-ва | Коморы |
| `list.Country.CD` | Congo, Democratic Republic of the | Конго, Демократическая республика | Демократическая Республика Конго |
| `list.Country.CG` | Congo, Republic of the | Конго, Республика | Республика Конго |
| `list.Country.CK` | Cook Islands | Кука о-ва | Острова Кука |
| `list.Country.CI` | Cote d'Ivoire | Кот-д'Ивуар | Кот-д’Ивуар |
| `list.Country.FK` | Falkland Islands (Islas Malvinas) | Фолклендские (Мальвинские) о-ва | Фолклендские (Мальвинские) острова |
| `list.Country.FO` | Faroe Islands | Фарерские о-ва | Фарерские острова |
| `list.Country.GG` | Guernsey | Гернси о-в | Гернси |
| `list.Country.HM` | Heard Island and McDonald Islands | Херд о-в и Макдональд о-ва | Остров Херд и острова Макдональд |
| `list.Country.VA` | Holy See (Vatican City) | Ватикан, Государство-город | Ватикан |
| `list.Country.IM` | Isle of Man | Мэн о-в | Остров Мэн |
| `list.Country.JE` | Jersey | Джерси о-в | Джерси |
| `list.Country.KP` | Korea, North | Корея Северная | Северная Корея |
| `list.Country.KR` | Korea, South | Корея Южная | Южная Корея |
| `list.Country.KG` | Kyrgyzstan | Киргизстан | Киргизия |
| `list.Country.MV` | Maldives | Мальдивские о-ва | Мальдивы |
| `list.Country.MH` | Marshall Islands | Маршаллова о-ва | Маршалловы Острова |
| `list.Country.YT` | Mayotte | Майотта о-в | Майотта |
| `list.Country.MS` | Montserrat | Монтсеррат, о-в | Монтсеррат |
| `list.Country.MA` | Morocco | Морокко | Марокко |
| `list.Country.AN` | Netherlands Antilles | Нидерландские Антильские о-ва | Нидерландские Антильские острова |
| `list.Country.NC` | New Caledonia | Новая Каледония, о-в | Новая Каледония |
| `list.Country.NU` | Niue | Ниуэ, о-в | Ниуэ |
| `list.Country.NF` | Norfolk Island | Норфолк, о-в | Остров Норфолк |
| `list.Country.MP` | Northern Mariana Islands | Северные Марианские о-ва | Северные Марианские острова |
| `list.Country.PK` | Pakistan | пакистан | Пакистан |
| `list.Country.PG` | Papua New Guinea | Папуа - Новая Гвинея | Папуа — Новая Гвинея |
| `list.Country.PN` | Pitcairn Islands | Питкэрн, о-ва | Острова Питкэрн |
| `list.Country.SH` | Saint Helena | Святой Елены, о-в | Остров Святой Елены |
| `list.Country.BL` | Saint Barthelemy | Сен-Бартелеми́ | Сен-Бартелеми |
| `list.Country.SC` | Seychelles | Сейшельские о-ва | Сейшелы |
| `list.Country.SB` | Solomon Islands | Соломоновы о-ва | Соломоновы Острова |
| `list.Country.GS` | South Georgia and the South Sandwich Islands | Южная Георгия и Южные Сандвичевы Острова | Южная Георгия и Южные Сандвичевы острова |
| `list.Country.SJ` | Svalbard | Шпицберген, о-в | Шпицберген |
| `list.Country.BS` | The Bahamas | Багамские о-ва | Багамы |
| `list.Country.TC` | Turks and Caicos Islands | Теркс и Кайкос, о-ва | Теркс и Кайкос |
| `list.Country.VI` | Virgin Islands | Виргинские о-ва | Виргинские острова (США) |

### Country names kept as UNA has them (open)

These six are as UNA's pack has them. The Russian editor proposed «Беларусь», «Молдова», «Мьянма», «Эсватини», «Северная Македония» and «Чехия»; the owner decides.

| Key | English | As it is (UNA's) |
|---|---|---|
| `list.Country.BY` | Belarus | Белоруссия |
| `list.Country.MD` | Moldova | Молдавия |
| `list.Country.MM` | Burma | Бирма |
| `list.Country.SZ` | Swaziland | Свазиленд |
| `list.Country.MK` | Macedonia, The Former Yugoslav Republic of | Македония |
| `list.Country.CZ` | Czech Republic | Чешская Республика |

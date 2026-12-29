## Common actions

play-all = Слушать все
play-now = Воспроизвести сейчас
play-next = Воспроизвести далее
play-label = Воспроизвести
shuffle-label = Перемешать
shuffle-play = Перемешать и слушать
mix-pill-label = Запустить микс
playing-from = Источник
mix-of = Микс: { $title } - { $artist }
radio-of = Радио: { $title } - { $artist }
start-mix = Запустить микс
add-to-queue = Добавить в очередь
remove-from-queue = Удалить из очереди
move-to-autoplay = Переместить в автовоспроизведение
show-all = Показать все
show-more-older = Показать ещё (более ранних: { $n })
show-more-count = Показать ещё ({ $n })
go-to-album = Перейти к альбому
go-to-artist = Перейти к исполнителю
copy-link = Копировать ссылку
download = Скачать
remove-download = Удалить скачанное
link-copied = Ссылка скопирована
subscribe = Подписаться
subscribed = Вы подписаны
fail-subscribe = Ошибка подписки на { $name }
fail-unsubscribe = Ошибка отмены подписки на { $name }
fail-hide-artist = Ошибка: не удалось скрыть { $name } из рекомендаций
fail-unhide-artist = Ошибка: не удалось вернуть { $name } в рекомендации
fail-remove-search-history = Ошибка: не удалось удалить { $query } из истории поиска
lyrics-menu = Текст песни
add-to-favorites = Добавить в понравившиеся
remove-from-favorites = Удалить из понравившихся
dont-recommend = Не рекомендовать
recommend-again = Снова рекомендовать
delete-playlist = Удалить плейлист
rename-playlist = Переименовать плейлист
export-playlist-csv = Экспорт в CSV
rename-playlist-title = Переименовать плейлист
rename-playlist-save = Сохранить
rename-playlist-cancel = Отмена
rename-playlist-placeholder = Новое название…
done-button = Готово
add-to-playlist = Добавить в плейлист
save-search = Поиск плейлистов
save-no-match = Нет плейлистов по запросу «{ $query }»

## Navigation & sidebar

nav-home = Главная
nav-explore = Навигатор
nav-search = Поиск
nav-history = История
nav-library = Библиотека
downloads-tab = Скачанное
sort-recent = Недавние действия
sort-az = От А до Я
sort-za = От Я до А
library-empty = Здесь пока ничего нет.
downloads-empty = Скачанного пока нет.
search-placeholder = Поиск в YouTube Music…
history-filter-placeholder = Поиск в истории…
playlist-filter-placeholder = Поиск в плейлисте…
no-playlists-sidebar = Плейлистов пока нет: создайте плейлист на боковой панели.
no-playlists-above = Плейлистов пока нет: создайте плейлист выше.
no-playlists-menu = Плейлистов пока нет: создайте плейлист на боковой панели.


## Text field edit menu

edit-cut = Вырезать
edit-copy = Копировать
edit-paste = Вставить
edit-select-all = Выделить всё

## New playlist dialog

new-playlist = Новый плейлист
new-playlist-tab-create = Создать
new-playlist-tab-import = Импорт по ссылке
new-playlist-title-label = Название
new-playlist-description-label = Описание
new-playlist-link-label = Ссылка на плейлист
new-playlist-title-placeholder = Мой плейлист
new-playlist-title-optional = По умолчанию исходное название
new-playlist-description-placeholder = Необязательно
new-playlist-visibility = Доступ
privacy-public = Открытый
privacy-unlisted = Доступ по ссылке
privacy-private = Закрытый
new-playlist-local-hint = Сохраняется на этом устройстве. Войдите, чтобы создать его и в YouTube Music.
new-playlist-link-placeholder = Вставьте ссылку на плейлист
new-playlist-import-hint = Песни подбираются в YouTube Music, причём версии песен предпочитаются клипам.
new-playlist-create = Создать
new-playlist-import = Импортировать
new-playlist-importing = Импорт…
new-playlist-progress = Прогресс: { $done }/{ $total }
import-summary-spotify-cap = По ссылкам Spotify загружаются только первые песни (не больше { $n }). Чтобы перенести весь плейлист, экспортируйте его в CSV (например, через Exportify) и импортируйте файл.
import-summary-partial =
    { $total ->
        [one] Из плейлиста удалось прочитать только { $got } из { $total } песни.
        [few] Из плейлиста удалось прочитать только { $got } из { $total } песен.
        [many] Из плейлиста удалось прочитать только { $got } из { $total } песен.
       *[other] Из плейлиста удалось прочитать только { $got } из { $total } песни.
    }
import-summary-more = и ещё { $n }
import-summary-missing = Не найдено в YouTube Music ({ $n }):
import-summary-added = Добавлено песен: { $added } из { $total }.
import-summary-repeats = Пропущено повторяющихся песен: { $n }.
import-summary-title = Импортирован плейлист { $title }
new-playlist-none-found = Ни одной песни не удалось найти в YouTube Music.
new-playlist-file-failed = Не удалось прочитать файл. Используйте экспорт CSV со столбцами названия и исполнителя.
new-playlist-import-failed-from = Не удалось прочитать плейлист { $platform }. Проверьте, что он открытый, или импортируйте экспорт CSV.
new-playlist-choose-file = Выбрать файл CSV
new-playlist-link-tooltip = Вставьте ссылку на плейлист из YouTube Music, Spotify, Apple Music или Deezer. Можно также выбрать файл экспорта CSV.
new-playlist-cancel = Отмена
new-playlist-bad-link = Это не ссылка на плейлист из YouTube Music, Spotify, Apple Music или Deezer.
new-playlist-import-failed = Не удалось прочитать плейлист. Проверьте ссылку или войдите, чтобы открыть закрытые плейлисты.
new-playlist-import-empty = В этом плейлисте нет песен, которые можно воспроизвести.
new-playlist-imported-title = Импортированный плейлист
playlist-imported =
    { $n ->
        [one] Импортирован плейлист { $title } ({ $n } песня).
        [few] Импортирован плейлист { $title } ({ $n } песни).
        [many] Импортирован плейлист { $title } ({ $n } песен).
       *[other] Импортирован плейлист { $title } ({ $n } песни).
    }
playlist-exported = Плейлист { $title } экспортирован в { $path }
playlist-imported-swapped = Импортирован плейлист { $title } (песен: { $n }, клипов заменено версиями песен: { $swapped }).

## Home

quick-picks = Быстрый выбор
from-library = Из вашей библиотеки
recommended-albums = Рекомендуемые альбомы
more-from = Ещё от исполнителя { $artist }
jump-back-in = Слушать снова
made-for-you = Для вас
discovery-link = Открытия
weekly-mix = Микс недели
forgotten = Забытые любимые треки
track-count =
    { $n ->
        [one] { $n } трек
        [few] { $n } трека
        [many] { $n } треков
       *[other] { $n } трека
    }
playlist-sub =
    { $n ->
        [one] Плейлист · { $n } песня
        [few] Плейлист · { $n } песни
        [many] Плейлист · { $n } песен
       *[other] Плейлист · { $n } песни
    }
home-empty-hint = Здесь появятся недавно прослушанные треки.
home-empty-hint2 = Начните вводить запрос в строке поиска выше: результаты появляются по мере ввода.
home-album-sub =
    { $n ->
        [one] Альбом · { $artist } · { $n } трек
        [few] Альбом · { $artist } · { $n } трека
        [many] Альбом · { $artist } · { $n } треков
       *[other] Альбом · { $artist } · { $n } трека
    }
discovery-hint-play = Сначала послушайте музыку и отметьте понравившиеся треки.
discovery-hint-like = Отметьте понравившуюся музыку, чтобы заполнить этот раздел.
weekly-empty = Микс недели: нечего добавить в очередь.
forgotten-empty = Забытые любимые треки: нечего добавить в очередь.
quick-empty = Быстрый выбор: пока нечего добавить в очередь.

## Search page

search-hint-empty = Введите запрос в строке поиска, чтобы найти музыку.
search-hint-short = Введите запрос в строке поиска выше: результаты появляются по мере ввода.
searching-short = Поиск…
searching-for = Поиск в YouTube Music: «{ $q }»…
suggest-hint = Лучшие результаты: Enter, чтобы показать все
link-hint = По вашей ссылке: Enter, чтобы воспроизвести
link-hint-open = По вашей ссылке: Enter, чтобы открыть
link-songs =
    { $n ->
        [one] { $n } песня
        [few] { $n } песни
        [many] { $n } песен
       *[other] { $n } песни
    }
playlist-sub-detail = Плейлист · { $detail }
artist-search-hint = Исполнители: Enter, чтобы открыть первого
link-not-found = По этой ссылке ничего не найдено
no-results = Результатов не найдено
no-songs-for = Нет песен по запросу «{ $q }».
no-albums-for = Нет альбомов по запросу «{ $q }».
no-artists-for = Нет исполнителей по запросу «{ $q }».
no-playlists-for = Нет плейлистов по запросу «{ $q }».
top-result = Лучший результат
artist-label = Исполнитель
album-label = Альбом
playlist-label = Плейлист
playlist-meta =
    { $n ->
        [one] { $n } песня · { $time }
        [few] { $n } песни · { $time }
        [many] { $n } песен · { $time }
       *[other] { $n } песни · { $time }
    }
playlist-unavailable-one = Ещё 1 песня из этого плейлиста в YouTube Music недоступна: её видео скрыто или удалено. Удалите её в YouTube Music.
playlist-unavailable-other =
    { $n ->
        [one] Ещё { $n } песня из этого плейлиста в YouTube Music недоступна: её видео скрыто или удалено. Удалите её в YouTube Music.
        [few] Ещё { $n } песни из этого плейлиста в YouTube Music недоступны: их видео скрыты или удалены. Удалите их в YouTube Music.
        [many] Ещё { $n } песен из этого плейлиста в YouTube Music недоступны: их видео скрыты или удалены. Удалите их в YouTube Music.
       *[other] Ещё { $n } песни из этого плейлиста в YouTube Music недоступны: их видео скрыты или удалены. Удалите их в YouTube Music.
    }
track-song = Песня
track-video = Видео
filter-all = Все
filter-songs = Песни
filter-albums = Альбомы
filter-artists = Исполнители
filter-playlists = Плейлисты
filter-videos = Видео
filter-community-playlists = Пользовательские плейлисты
filter-featured-playlists = Плейлисты YouTube Music
album-sub = Альбом · { $artist }
album-sub-year = Альбом · { $artist } · { $year }
playlist-sub-full = Плейлист · { $author } · { $detail }
type-to-search = Введите запрос для поиска в YouTube Music.
loading-playlist = Загрузка плейлиста { $label }…
search-results-label = Результаты поиска
result-gone = Этот результат больше недоступен: повторите поиск.

## Artist, album & playlist pages

popular = Популярное
albums-section = Альбомы
loading-album-songs = Загрузка песен альбома…
shelf-more = Ещё
artist-songs-albums = Песен: { $songs } · альбомов: { $albums } · { $total }
artist-queue-label = Исполнитель { $name }
album-queue-label = Альбом { $title }
playlist-queue-label = Плейлист { $title }
album-song-meta =
    { $n ->
        [one] { $artist } · { $n } песня · { $time }
        [few] { $artist } · { $n } песни · { $time }
        [many] { $artist } · { $n } песен · { $time }
       *[other] { $artist } · { $n } песни · { $time }
    }
album-song-meta-year =
    { $n ->
        [one] { $artist } · { $year } · { $n } песня · { $time }
        [few] { $artist } · { $year } · { $n } песни · { $time }
        [many] { $artist } · { $year } · { $n } песен · { $time }
       *[other] { $artist } · { $year } · { $n } песни · { $time }
    }
playlist-not-found = Плейлист не найден: { $id }
playlist-not-found-plain = Плейлист не найден.
album-not-cached = Альбома { $album } больше нет в кеше.
album-gone = Этого альбома больше нет в кеше.
section-empty = Здесь пока ничего нет.

## Lyrics & radio pages

lyrics-for = { $title } · текст песни
instrumental = [Инструментал]
no-lyrics = Для этого трека пока нет текста.
loading-lyrics = Загрузка текста ({ $provider })
no-track-selected = Ничего не выбрано: выберите песню, чтобы увидеть её текст.

## History page

history-title = История
history-plays =
    { $total ->
        [one] { $total } прослушивание
        [few] { $total } прослушивания
        [many] { $total } прослушиваний
       *[other] { $total } прослушивания
    }
history-songs =
    { $total ->
        [one] { $total } песня · YouTube Music
        [few] { $total } песни · YouTube Music
        [many] { $total } песен · YouTube Music
       *[other] { $total } песни · YouTube Music
    }
history-matches =
    { $total ->
        [one] { $total } совпадение
        [few] { $total } совпадения
        [many] { $total } совпадений
       *[other] { $total } совпадения
    }
history-today = Сегодня
history-yesterday = Вчера
history-this-week = На этой неделе
history-this-month = В этом месяце
history-last-week = На прошлой неделе
history-older = { $month } { $year } г.

## Time & greeting

greeting-morning = Доброе утро
greeting-day = Добрый день
greeting-evening = Добрый вечер
greeting-night = Доброй ночи
sync-never = никогда
sync-just-now = только что
sync-m = { $n } мин назад
sync-h = { $n } ч назад
sync-d = { $n } дн. назад
month-1 = январь
month-2 = февраль
month-3 = март
month-4 = апрель
month-5 = май
month-6 = июнь
month-7 = июль
month-8 = август
month-9 = сентябрь
month-10 = октябрь
month-11 = ноябрь
month-12 = декабрь

## Queue panel & player bar

queue-tab = Очередь
now-playing = Сейчас играет
mini-player = Мини-плеер
mini-open = Открыть
mini-close = Закрыть
np-song = Песня
np-video = Видео
video-fullscreen = Во весь экран
video-exit-fullscreen = Выйти из полноэкранного режима
video-pip = Картинка в картинке
video-pip-back = Вернуться в приложение
video-pip-title = Видео
video-in-pip = Воспроизводится в режиме «картинка в картинке»
video-play-here = Воспроизвести здесь
video-quality = Качество
nothing-queued = Очередь пуста
up-next = Далее
autoplay = Автовоспроизведение
clear-queue = Очистить очередь ({ $n })
save-queue = Сохранить как плейлист
save-queue-songs =
    { $n ->
        [one] { $n } песня из очереди
        [few] { $n } песни из очереди
        [many] { $n } песен из очереди
       *[other] { $n } песни из очереди
    }
save-queue-cta = Сохранить
save-queue-empty = В очереди нечего сохранять.
save-queue-include-autoplay = Включая автовоспроизведение
save-queue-is-playlist = Эта очередь уже является плейлистом.
nothing-playing = Ничего не воспроизводится
volume = Громкость { $pct }%
volume-muted = Громкость { $pct }% (без звука)
repeat-off = выкл.
repeat-all = все
repeat-one = один

## Dialogs

signout-title = Выйти?
signout-body = Сохранённый сеанс на этом устройстве будет удалён. Локальная библиотека останется на месте.
sign-out = Выйти
stay-signed-in = Не выходить
delete-playlist-title = Удалить этот плейлист?
delete-playlist-body =
    { $n ->
        [one] Плейлист { $title } ({ $n } песня) будет удалён из библиотеки. Это действие нельзя отменить.
        [few] Плейлист { $title } ({ $n } песни) будет удалён из библиотеки. Это действие нельзя отменить.
        [many] Плейлист { $title } ({ $n } песен) будет удалён из библиотеки. Это действие нельзя отменить.
       *[other] Плейлист { $title } ({ $n } песни) будет удалён из библиотеки. Это действие нельзя отменить.
    }
keep-playlist = Оставить плейлист
import-choice-title = У вас здесь уже есть библиотека
import-choice-body = На этом устройстве понравившихся треков: { $favorites }, плейлистов: { $playlists }. Понравившиеся из YouTube Music заменят локальные, а изменения, ожидающие синхронизации, будут отброшены.
import-choice-keep = Оставить мои плейлисты
import-choice-keep-hint = Оставить: плейлисты сохранятся. Те, которых нет в аккаунте, останутся только на этом устройстве.
import-choice-fresh = Начать заново
import-choice-fresh-hint = Начать заново: плейлисты на этом устройстве будут удалены, затем импортируются ваши.
import-choice-cancel = Отмена
playlist-synced = Синхронизирован с YouTube Music
playlist-synced-offline = В YouTube Music · войдите, чтобы синхронизировать
playlist-uploading = Загрузка в YouTube Music…
playlist-local = Только на этом устройстве
upload-playlist = Загрузить в YouTube Music
stop-playlist-sync = Отключить синхронизацию
playlist-sync-stopped = Плейлист { $title } теперь хранится только на этом устройстве. Копия в YouTube Music не изменена.
upload-needs-signin = Ошибка загрузки: сначала войдите в аккаунт.
uploading-playlist = Загрузка плейлиста { $title } в YouTube Music…
enable-scrobbling = Включить скробблинг
scrobble-lb-placeholder = Токен ListenBrainz…

## Settings

settings-title = Настройки
settings-search-placeholder = Поиск по настройкам
settings-no-match = Нет настроек, подходящих под «{ $query }».
account-not-signed-in = Вход не выполнен
language-section = Язык
playback-section = Воспроизведение
appearance-section = Внешний вид
display-font = Шрифт интерфейса (применится после перезапуска)
stale-font-note = Это семейство шрифтов больше не установлено: используется запасной шрифт, пока вы не выберете другой.
relaunch-to-apply = Перезапустить, чтобы применить
interface-scale = Масштаб интерфейса: { $pct }%
scale-hint = Масштабирует текст и элементы управления вместе.
theme-label = Тема
theme-system = Как в системе
theme-light-pick = Тема в светлом режиме
theme-dark-pick = Тема в тёмном режиме
theme-import = Импортировать тему
theme-open-folder = Открыть папку тем
theme-reload = Перезагрузить темы
theme-hint = Темы - это файлы .toml или .json (или скины Winamp .wsz) в папке тем. Скопируйте любой, чтобы создать свою.
theme-failures = Некоторые файлы тем не удалось использовать:
theme-import-failed = Ошибка импорта темы: { $reason }
theme-folder-failed = Ошибка: не удалось открыть папку тем.
accent-from-art = Акцентный цвет из обложки альбома
window-backdrop = Фон окна
window-backdrop-off = Выкл.
window-backdrop-unsupported = Нужна Windows 11 версии 22H2 или новее.
skin-resize-hint = Потяните за правый нижний угол мини-плеера Winamp, чтобы изменить его размер.
skin-unreadable = Не удалось прочитать скин Winamp этой темы: мини-плеер сохранит обычный вид.
theme-font-restart = Перезапустите yutu-mux, чтобы использовать шрифт этой темы.
theme-warnings = Пропущено в файле этой темы:
animations-section = Анимации
enable-animations = Включить анимации
animation-duration = Длительность анимации: { $ms } мс
connections-section = Подключения
lyrics-section = Текст песни
lyrics-back-to-autoscroll = Вернуться к автопрокрутке
lyrics-romaji = Показывать romaji под японскими текстами
lyrics-romaji-tooltip = Romaji создаётся автоматически, поэтому может содержать неточности.
lyrics-romaji-hint = Один раз загружается японский словарь (около 46 МБ).
lyrics-romaji-preparing = Настройка японского словаря…
lyrics-romaji-failed = Не удалось настроить romaji. Проверьте подключение, затем выключите и снова включите параметр, чтобы повторить.
np-tab-comments = Комментарии
np-tab-related = Похожие
np-lyrics-provider = Источник текстов
np-romaji = Ромадзи
np-lyrics-size = Размер текста песни
np-karaoke = Караоке
np-karaoke-vocals = Вокал
np-karaoke-lead = Только основной вокал
np-karaoke-downloading = Загрузка { $pct }%
np-karaoke-preparing = Подготовка…
np-karaoke-failed = Не удалось запустить, включите снова для повтора
lyrics-translate = Переводить текст песни
lyrics-translate-default = Язык перевода по умолчанию
lyrics-translate-app-language = Язык приложения ({ $lang })
lyrics-translate-default-pick = По умолчанию ({ $lang })
lyrics-translate-offline = Перевод недоступен: нет связи с Google Переводчиком. Повтор через минуту.
lyrics-translate-refused = Перевод недоступен: Google Переводчик отклонил запрос (часто из-за слишком частых запросов). Повтор через минуту.
lyrics-translate-unreadable = Перевод недоступен: не удалось прочитать ответ Google Переводчика. Повтор через минуту.
np-translate = Перевод
np-translate-language = Перевести на
comments-loading = Загрузка комментариев…
comments-none = У этой песни нет комментариев
comments-error = Не удалось загрузить комментарии
comments-more = Показать ещё комментарии
comment-replies = { $n ->
    [one] { $n } ответ
    [few] { $n } ответа
   *[many] { $n } ответов
}
related-loading = Загрузка похожей музыки…
related-none = Для этой песни нет похожей музыки
related-error = Не удалось загрузить похожую музыку
up-next-empty = Дальше ничего нет
cookie-section-title = Аккаунт
signed-in-cookies = Вы вошли в YouTube Music
sign-in-google = Войти через Google
sign-in-explainer = Страница входа Google откроется в отдельном окне. Ваш пароль передаётся только Google.
sign-in-unavailable = Окно входа не установлено. Переустановите yutu-mux, чтобы войти.
sign-in-window-title = Вход в YouTube Music
sign-in-waiting = Завершите вход в окне Google…
session-revoked = Ошибка проверки сеанса: Google выполнил выход из аккаунта. Войдите снова в настройках.
sync-section-title = Синхронизация изменений из веба
sync-now = Синхронизировать
auto-sync-label = Автосинхронизация каждые 15 мин
report-plays-label = Добавлять прослушивания в историю YouTube Music
report-plays-hint = Песни, прослушанные 30 секунд, учитываются в YouTube Music: в истории, рекомендациях и вашем годовом итоге.
last-sync = Последняя синхронизация: { $ago }
needs-innertube-sync = Для синхронизации нужен `--features innertube`.
needs-innertube-import = Для входа нужен `--features innertube`.
needs-innertube-playlists = Для плейлистов нужен `--features innertube`.
needs-innertube-radio = Для радио нужен `--features innertube`.
needs-innertube-search-offline = Для настоящего поиска нужен `--features innertube` (офлайн-сборка).
needs-update-check = Для проверки обновлений нужен `--features update`.
ready-status = Готово: найдите музыку.

## About (Settings)

about-section = О приложении
about-version = Версия { $version }
about-license = Лицензия MIT: свободное ПО, см. LICENSE.
about-source = Исходный код на GitHub
about-notices = Встроенный шрифт: Adwaita Sans (OFL-1.1). Значки: Lucide (ISC).
about-backend = Воспроизведение использует системную libmpv (GPL-2.0); сборка только с rodio свободна от GPL.
check-for-updates = Проверить обновления
checking-for-updates = Проверка обновлений…
update-available = Доступна новая версия { $tag }, список изменений здесь.
update-title = Доступна новая версия
update-and-restart = Обновить и перезапустить
omit-version = Пропустить эту версию
update-later = Обновить позже
update-progress = Загрузка обновления… { $pct }%
update-progress-unknown = Загрузка обновления…
update-installing = Установка обновления…
update-no-build = Для этой платформы нет сборки обновления.
up-to-date = Установлена последняя версия ({ $version }).

## Equalizer (Settings)

enable-custom-eq = Включить свой эквалайзер
eq-preamp = Предусилитель: { $db } дБ
eq-needs-mpv = Эквалайзеру нужен движок mpv: установите libmpv или пересоберите с --features mpv.
eq-no-device = Эквалайзер: нет аудиоустройства.
eq-saved = Эквалайзер: { $name } (сохранено; включите эквалайзер, чтобы услышать)
eq-preset-invalid = Недопустимый пресет эквалайзера: { $e }.
eq-preset-unknown = Неизвестный пресет эквалайзера: { $name }.
eq-adjusting = Эквалайзер: { $name } (настройка…)
eq-no-device-name = Эквалайзер: { $name } (нет аудиоустройства)
eq-active = Эквалайзер: { $name } (работает через { $backend })
eq-failed = Эквалайзер: { $name } (сохранено; { $e })
eq-off-no-device = Эквалайзер выключен (нет аудиоустройства)
eq-off-skipped = Эквалайзер выключен (обход в { $backend })
eq-off-failed = Эквалайзер выключен (сохранено; { $e })

## Volume leveling (Settings)

volume-leveling = Выравнивать громкость между песнями
volume-leveling-hint = Все песни звучат примерно одинаково громко.
karaoke-cpu = Запускать караоке на CPU
karaoke-cpu-hint = Использует больше памяти, чем GPU.
karaoke-gpu-failed = GPU не смог запустить караоке, поэтому работает CPU.
hide-explicit-label = Скрывать песни с ненормативной лексикой
hide-explicit-hint = Песни с пометкой E исчезнут из поиска, альбомов, исполнителей, плейлистов и автовоспроизведения.
downloaded-playlist-label = Показывать плейлист «Downloads»
downloaded-playlist-hint = Все скачанные песни в одном плейлисте.
download-folder = Папка для скачивания
open-folder = Открыть
change-folder = Изменить
default-folder = По умолчанию
moving-downloads = Перемещение скачанного…
download-folder-missing = Эта папка сейчас недоступна.
download-videos = Скачивать видео
download-videos-hint = Сохранять и клип, если он есть у песни.
storage-used = Занято места
hide-downloads = Скрыть список
remove-all-downloads = Удалить всё
remove-all-videos = Удалить все видео
remove-all-downloads-ask = Удалить всё скачанное с этого устройства?
remove-all-videos-ask = Удалить все скачанные видео с этого устройства?
remove-word = Удалить
downloads-progress = Скачано { $done } из { $total }
downloads-saved = Сохранено на этом устройстве
discord-presence-label = Показывать в Discord
discord-presence-hint = Играющая песня появится в вашем профиле Discord.
log-volume-label = Логарифмическая громкость
log-volume-hint = Шаги громкости соответствуют восприятию на слух, для точной настройки на низкой громкости.
leveling-on = Выравнивание громкости включено
leveling-off = Выравнивание громкости выключено
leveling-saved = Выравнивание громкости сохранено (для работы нужен движок mpv)
leveling-failed = Ошибка выравнивания громкости: { $e }
karaoke-saved = Караоке сохранено (нужен бэкенд mpv)
karaoke-unavailable = Караоке недоступно в этой системе
karaoke-failed = Ошибка караоке: { $e }

## Debug panel (debug-panel feature only)

error-section-title = Последние ошибки воспроизведения
no-errors = Ошибок не записано.
cache-section-title = Кеши в памяти (все ограничены)
cache-census = обложки { $art } · каталог { $catalog } · тексты { $lyrics } · url потоков { $urls } · история { $history } · поиски { $searches }

## Statuses - playback (status bar, debug-panel builds only)

playing-line = Воспроизводится: { $title } · { $artist }.
paused-line = Пауза: { $title } · { $artist }.
paused-word = Пауза.
resumed-word = Продолжено.
stopped-word = Остановлено.
loading-track = Загрузка: { $title } · { $artist }…
stream-no-device = Поток готов, но нет аудиоустройства.
stream-fetched-no-device = Поток { $video_id } получен, но нет аудиоустройства.
fetching-lyrics = Загрузка текста ({ $provider }).
fetching-info = Загрузка сведений о { $id }…
no-audio-device = Нет аудиоустройства.
repeat-line = Повтор: { $mode }.
desktop-repeat = Повтор: { $mode } (рабочий стол).
desktop-paused = Пауза (рабочий стол).
desktop-resumed = Продолжено (рабочий стол).
desktop-stopped = Остановлено (рабочий стол).

## Statuses - queue & playlists (status bar, debug-panel builds only)

queued-tracks =
    { $n ->
        [one] { $label }: в очередь добавлен { $n } трек.
        [few] { $label }: в очередь добавлено { $n } трека.
        [many] { $label }: в очередь добавлено { $n } треков.
       *[other] { $label }: в очередь добавлено { $n } трека.
    }
nothing-to-queue = { $label }: нечего добавить в очередь.
nothing-to-play = { $label }: нечего воспроизвести.
nothing-to-play-yet = { $label }: пока нечего воспроизвести.
no-track-at = Нет трека с индексом { $i }.
no-autoplay-at = В автовоспроизведении нет элемента с индексом { $i }.
queue-next = Далее в очереди: { $title } · { $artist }.
queued-confirm = Добавлено в очередь: { $title } · { $artist }.
queued-confirm-press = Добавлено в очередь: { $title } · { $artist } (нажмите «Воспроизвести»).
removed-from-queue = { $id } удалён из очереди.
not-in-queue = Нет в очереди: { $id }.
removed-from-autoplay = { $title } удалён из автовоспроизведения.
moved-to-autoplay = { $title } перемещён в автовоспроизведение.
queue-reordered = Порядок очереди изменён.
playlist-reordered = Порядок плейлиста изменён.
playlist-nothing-to-queue = Плейлист { $title }: нечего добавить в очередь.
playlist-queued =
    { $n ->
        [one] Плейлист { $title }: в очередь добавлен { $n } трек.
        [few] Плейлист { $title }: в очередь добавлено { $n } трека.
        [many] Плейлист { $title }: в очередь добавлено { $n } треков.
       *[other] Плейлист { $title }: в очередь добавлено { $n } трека.
    }
playlist-nothing-playable = Плейлист { $label }: нечего воспроизвести.
playlist-detail-error = Плейлист { $label } ({ $id }): { $e }.
playlist-created = Создан плейлист { $title } ({ $id }).
already-in-favorites = Уже в понравившихся: { $title }.
added-to-favorites = { $title } добавлен в понравившиеся.
added-favorite = Добавлено в понравившиеся: { $id }.
added-favorite-fetching = Добавлено в понравившиеся: { $id } (загрузка сведений…).
removed-favorite = Удалено из понравившихся: { $id }.
track-not-in-favorites = { $id } нет в понравившихся.
removed-track-favorites = { $id } удалён из понравившихся.
removed-track-playlist = { $id } удалён из { $title }.
playlist-readonly = Плейлист { $id } встроенный (только чтение) или отсутствует.
already-in-playlist = Уже в { $list }: { $title }.
added-to-playlist = { $title } добавлен в { $list }.
album-added-to-playlist =
    { $n ->
        [one] В { $list } добавлена { $n } песня из { $title }.
        [few] В { $list } добавлено { $n } песни из { $title }.
        [many] В { $list } добавлено { $n } песен из { $title }.
       *[other] В { $list } добавлено { $n } песни из { $title }.
    }
favorites-locked = Понравившиеся встроены, их нельзя удалить.
playlist-locked = Плейлист { $id } встроенный, его нельзя удалить.
deleted-playlist = Плейлист { $id } удалён.
renamed-playlist = Плейлист переименован в { $title }.
playlist-name-empty = Название плейлиста пустое.
no-album-for = Нет альбома для { $title } · { $artist }.
undislike-removed = Метка «не рекомендовать» снята для { $id }.
disliked = { $id } больше не будет рекомендоваться.
starting-mix = Запуск микса для { $title } · { $artist }…
mix-no-results = Микс (основа { $seed }): ничего не найдено.
scrobbled-to = Скробблинг в { $target } выполнен.
restored-songs =
    { $n ->
        [one] Восстановлена { $n } сохранённая песня.
        [few] Восстановлено { $n } сохранённые песни.
        [many] Восстановлено { $n } сохранённых песен.
       *[other] Восстановлено { $n } сохранённой песни.
    }

## Statuses - import & sync (status bar, debug-panel builds only)

importing-title = Импорт библиотеки
importing-library = Импорт библиотеки…
importing-tracks = Импорт библиотеки…
import-progress-songs = Песни: { $shown }/{ $expected }
import-progress-songs-simple =
    { $shown ->
        [one] { $shown } песня
        [few] { $shown } песни
        [many] { $shown } песен
       *[other] { $shown } песни
    }
import-progress-detail = Песни: { $songs } · понравившиеся: { $liked } · плейлисты: { $done }/{ $total }
import-progress-reading = Песни: { $shown } · понравившиеся: { $liked } · чтение библиотеки…
import-done-line = { $head }: треков в библиотеке: { $n } (понравившихся: { $m }).
import-fetching-line = { $head }: песен: { $n } (понравившихся: { $m }), загрузка плейлистов ({ $total })…
import-done-lists = { $head }: готово. Песен: { $songs } (понравившихся: { $liked }), плейлистов: { $total }.
playlist-fetch-progress = Плейлист «{ $title }» загружен (треков: { $n }) - { $done }/{ $total }.
cookie-session-lost = Сеанс завершён: войдите снова в настройках.
cookie-cleared = Сеанс cookie удалён.
created-on-youtube = Плейлист { $title } создан в YouTube ({ $server_id }): локальный список удалён.
created-synced = Создан плейлист { $title } (синхронизирован с YouTube).
import-head-cookie = Импорт cookie
import-head-signin = Вход
import-head-library = Импорт
import-head-sync = Синхронизация
sync-needs-signin = Для синхронизации нужно войти (cookie или Google).
relaunch-cancelled = Перезапуск отменён: не удалось сохранить сеанс.

## Statuses - sign-in & misc (status bar, debug-panel builds only)

google-device-code = Запрос кода устройства у Google…
google-signin-first = Сначала нажмите «Войти через Google».
checking-approval = Проверка подтверждения…
signed-in-importing = Вход выполнен: импорт библиотеки…
signed-out-token = Выход выполнен (файл токена удалён).
google-signin-needed = Сначала войдите через Google.
reading-library = Чтение библиотеки и подключение к YouTube Music…

## Errors (status bar, shown in all builds)

# Lowercase words, comma separated: every failure message below (and
# every other failure line) contains one, no info line does. Release
# builds show only status lines that contain one.
failure-markers = ошиб
fail-search = Ошибка поиска
fail-mix = Ошибка микса
fail-sync = Ошибка синхронизации
fail-signout = Ошибка выхода
fail-export = Ошибка экспорта { $title }
fail-download = Ошибка скачивания { $title }
fail-download-folder = Ошибка смены папки для скачивания
fail-remove-download = Ошибка удаления: песня входит в { $title }
fail-signin = Ошибка входа
fail-check = Ошибка проверки
fail-hint-rate-limited = YouTube ограничивает эту сеть, повторите попытку через несколько минут
fail-update-check = Ошибка проверки обновлений
fail-update-download = Ошибка загрузки обновления
fail-update-install = Ошибка установки обновления
fail-update-restart = Ошибка перезапуска после обновления
fail-live-top = Ошибка загрузки популярных треков
fail-artist-shelves = Ошибка загрузки страницы исполнителя
fail-live-album = Ошибка загрузки песен альбома
fail-live-playlist = Ошибка загрузки песен плейлиста
fail-artist-lookup = Ошибка поиска исполнителя
fail-album-lookup = Ошибка поиска альбома
fail-scrobble-save = Ошибка сохранения данных для скробблинга
fail-scrobble-target = Ошибка скробблинга в { $target }
fail-playback = Ошибка воспроизведения: { $title }
fail-playback-tail = Ошибка воспроизведения: { $title } (конец очереди)
fail-youtube-op = Ошибка YouTube ({ $what }) для { $track } (сохранено локально)
fail-created-local = Плейлист { $title } создан локально (ошибка синхронизации с YouTube)
fail-kept-locally = { $detail } (сохранено локально)
import-failed-cookie = Ошибка импорта cookie
import-failed-signin = Ошибка входа
import-failed-library = Ошибка импорта библиотеки
import-failed-sync = Ошибка синхронизации
verb-like = лайк
verb-unlike = снятие лайка
verb-dont-recommend = «не рекомендовать»
verb-clear-dislike = снятие «не рекомендовать»
stream-retrying = Ошибка потока, повтор ({ $attempt }/{ $max })…
stream-skipped = Пропущено: { $title }. Ошибка потока, попыток: { $max }.
lyrics-failed = Ошибка загрузки текста: { $e }
import-done-lists-errors = { $head }: готово с ошибками. Песен: { $songs } (понравившихся: { $liked }), плейлистов: { $done }/{ $total }.
playlist-fetch-failed = Ошибка плейлиста «{ $title }» ({ $e }) - { $done }/{ $total }.

## Cast (player bar cast button and device picker)

cast-to-device = Воспроизвести на колонке
cast-experimental = Трансляция пока экспериментальная: некоторые колонки могут не работать или требовать исключения в брандмауэре.
cast-this-computer = Этот компьютер
cast-hint = Колонки Google Cast (Chromecast, Nest) и DLNA (Sonos, смарт-телевизоры) в этой сети.
cast-searching = Поиск колонок…
cast-none-found = Колонки не найдены. Проверьте, что они подключены к той же сети Wi-Fi.
cast-search-again = Повторить поиск
cast-connecting = Подключение…
cast-playing-on = Воспроизводится на { $name }
cast-eq-note = Во время трансляции эквалайзер выключен (звук воспроизводит колонка).
cast-connect-failed = Ошибка трансляции на { $name }
cast-lost = Ошибка трансляции на { $name }: соединение потеряно, пауза здесь
cast-play-failed = Ошибка трансляции: { $name } не может воспроизвести эту песню

## Recognize song (search bar listen button and its dialog)

recognize-song = Распознать песню
recognize-this-computer = Этот компьютер
recognize-microphone = Микрофон
recognize-hint-system = Включите песню в другом приложении (вкладка браузера, видео) и не останавливайте её.
recognize-hint-mic = Поднесите микрофон ближе к источнику музыки.
recognize-listen = Слушать
recognize-listen-again = Слушать снова
recognize-listening = Слушаю…
recognize-paused-note = Ваша музыка на паузе, пока идёт распознавание.
recognize-stop = Остановить
recognize-no-match = Совпадений нет
recognize-no-match-hint = Попробуйте ещё раз, сделав песню чуть громче, или с другого её фрагмента.
recognize-unsupported-system = Этот компьютер не может записывать собственный звук. В Linux установите pulseaudio-utils (parec) или pipewire либо используйте микрофон.
recognize-unsupported-mic = Не удаётся записывать с микрофона. Проверьте, что приложению разрешено его использовать.
recognize-no-device = Нет аудиоустройства для записи.
recognize-nothing-playing = Похоже, ничего не воспроизводится. Включите песню и послушайте снова.
recognize-nothing-heard = Микрофон ничего не услышал. Подойдите ближе к музыке и послушайте снова.
recognize-offline = Не удалось связаться со службой распознавания. Проверьте подключение.
recognize-rate-limited = Слишком много попыток. Подождите { $secs } с и послушайте снова.
recognize-recorder-failed = Запись неожиданно прервалась. Послушайте снова, чтобы повторить.
recognize-privacy = Отправляется только цифровой отпечаток звука, а не сама запись.

## Info dialogs (song, album and artist menus) and the lyrics credits

song-info = О песне
album-info = Об альбоме
artist-info = Об исполнителе
info-credits = Участники и создатели
info-loading = Загрузка сведений…
info-no-credits = В YouTube Music нет сведений об участниках этой песни.
info-no-details = В YouTube Music нет сведений об этом.
explore-failed = Не удалось загрузить эту страницу. Проверьте подключение.
info-failed = Не удалось загрузить сведения. Проверьте подключение.
info-album = Альбом
info-artist = Исполнитель
info-length = Длительность
info-plays = Прослушивания
info-audio = Аудио
info-type = Тип
info-type-song = Песня
info-type-video = Клип
info-explicit = Ненормативная лексика
info-release = Выпуск
info-tracks = Треки
info-audience = Аудитория
info-views = Просмотры
info-subscribers = Подписчики
info-about = Описание

## Keyboard shortcuts (Settings)

shortcuts-section = Сочетания клавиш
shortcuts-help = Нажмите на сочетание, затем на новые клавиши. Backspace удаляет его.
shortcut-press = Нажмите клавишу…
shortcut-not-set = Не задано
shortcut-reset-all = Сбросить все сочетания
shortcut-play-pause = Воспроизведение / пауза
shortcut-next = Следующий трек
shortcut-prev = Предыдущий трек
shortcut-seek-forward = Вперёд на 5 секунд
shortcut-seek-back = Назад на 5 секунд
shortcut-seek-percent = Перейти к { $pct }%
shortcut-volume-up = Громче
shortcut-volume-down = Тише
shortcut-mute = Выключить / включить звук
shortcut-shuffle = Перемешать
shortcut-repeat = Повтор
shortcut-like = Добавить в понравившиеся
shortcut-search = Поиск
shortcut-fullscreen = Плеер во весь экран
shortcut-mini-player = Мини-плеер
shortcut-settings = Настройки
shortcut-back = Назад
shortcut-forward = Вперёд
shortcut-scale-up = Крупнее интерфейс
shortcut-scale-down = Мельче интерфейс
shortcut-scale-reset = Сбросить масштаб
shortcut-find = Поиск на странице

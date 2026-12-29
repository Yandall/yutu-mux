## Common actions

play-all = Riproduci tutto
play-now = Riproduci ora
play-next = Riproduci dopo
play-label = Riproduci
shuffle-label = Casuale
shuffle-play = Riproduzione casuale
mix-pill-label = Avvia mix
playing-from = In riproduzione da
mix-of = Mix di { $title } - { $artist }
radio-of = Radio di { $title } - { $artist }
start-mix = Avvia mix
add-to-queue = Aggiungi alla coda
remove-from-queue = Rimuovi dalla coda
move-to-autoplay = Sposta nella riproduzione automatica
show-all = Mostra tutto
show-more-older =
    { $n ->
        [one] Mostra altro ({ $n } meno recente)
       *[other] Mostra altro ({ $n } meno recenti)
    }
show-more-count = Mostra altro ({ $n })
go-to-album = Vai all'album
go-to-artist = Vai all'artista
copy-link = Copia link
download = Scarica
remove-download = Rimuovi download
link-copied = Link copiato
subscribe = Iscriviti
subscribed = Iscritto
fail-subscribe = Iscrizione a { $name } non riuscita
fail-unsubscribe = Annullamento dell'iscrizione a { $name } non riuscito
fail-hide-artist = Impossibile nascondere { $name } dai consigli
fail-unhide-artist = Impossibile consigliare di nuovo { $name }
fail-remove-search-history = Impossibile rimuovere { $query } dalla cronologia delle ricerche
lyrics-menu = Testo
add-to-favorites = Aggiungi ai preferiti
remove-from-favorites = Rimuovi dai preferiti
dont-recommend = Non consigliare
recommend-again = Consiglia di nuovo
delete-playlist = Elimina playlist
rename-playlist = Rinomina playlist
export-playlist-csv = Esporta in CSV
rename-playlist-title = Rinomina playlist
rename-playlist-save = Salva
rename-playlist-cancel = Annulla
rename-playlist-placeholder = Nuovo nome…
done-button = Fatto
add-to-playlist = Aggiungi a playlist
save-search = Cerca nelle playlist
save-no-match = Nessuna playlist corrisponde a "{ $query }"

## Navigation & sidebar

nav-home = Home
nav-explore = Esplora
nav-search = Cerca
nav-history = Cronologia
nav-library = Raccolta
downloads-tab = Download
sort-recent = Attività recente
sort-az = Dalla A alla Z
sort-za = Dalla Z alla A
library-empty = Ancora niente qui.
downloads-empty = Ancora nessun download.
search-placeholder = Cerca su YouTube Music…
history-filter-placeholder = Cerca nella cronologia…
playlist-filter-placeholder = Cerca nella playlist…
no-playlists-sidebar = Ancora nessuna playlist: creane una nella barra laterale.
no-playlists-above = Ancora nessuna playlist: creane una qui sopra.
no-playlists-menu = Ancora nessuna playlist: creane una nella barra laterale.


## Text field edit menu

edit-cut = Taglia
edit-copy = Copia
edit-paste = Incolla
edit-select-all = Seleziona tutto

## New playlist dialog

new-playlist = Nuova playlist
new-playlist-tab-create = Crea
new-playlist-tab-import = Importa da link
new-playlist-title-label = Titolo
new-playlist-description-label = Descrizione
new-playlist-link-label = Link della playlist
new-playlist-title-placeholder = La mia playlist
new-playlist-title-optional = Se vuoto, nome originale
new-playlist-description-placeholder = Facoltativa
new-playlist-visibility = Visibilità
privacy-public = Pubblica
privacy-unlisted = Non in elenco
privacy-private = Privata
new-playlist-local-hint = Salvata su questo dispositivo. Accedi per crearla anche su YouTube Music.
new-playlist-link-placeholder = Incolla il link di una playlist
new-playlist-import-hint = I brani vengono cercati su YouTube Music, preferendo le versioni brano ai video musicali.
new-playlist-create = Crea
new-playlist-import = Importa
new-playlist-importing = Importazione…
new-playlist-progress = Avanzamento { $done }/{ $total }
import-summary-spotify-cap = I link di Spotify importano al massimo i primi { $n } brani. Per l'intera playlist, esportala in CSV (ad esempio con Exportify) e importa il file.
import-summary-partial = Brani letti dalla playlist: solo { $got } su { $total }.
import-summary-more = e altri { $n }
import-summary-missing =
    { $n ->
        [one] { $n } non trovato su YouTube Music:
       *[other] { $n } non trovati su YouTube Music:
    }
import-summary-added = Brani aggiunti: { $added } su { $total }.
import-summary-repeats = Brani ripetuti saltati: { $n }.
import-summary-title = { $title } importata
new-playlist-none-found = Nessuno dei brani è stato trovato su YouTube Music.
new-playlist-file-failed = Impossibile leggere il file. Usa un'esportazione CSV con le colonne titolo e artista.
new-playlist-import-failed-from = Impossibile leggere la playlist di { $platform }. Verifica che sia pubblica, oppure importa un'esportazione CSV.
new-playlist-choose-file = Scegli file CSV
new-playlist-link-tooltip = Incolla il link di una playlist di YouTube Music, Spotify, Apple Music o Deezer. Puoi anche scegliere un file CSV esportato.
new-playlist-cancel = Annulla
new-playlist-bad-link = Questo non è il link di una playlist di YouTube Music, Spotify, Apple Music o Deezer.
new-playlist-import-failed = Impossibile leggere la playlist. Controlla il link, oppure accedi per le playlist private.
new-playlist-import-empty = La playlist non contiene brani riproducibili.
new-playlist-imported-title = Playlist importata
playlist-imported =
    { $n ->
        [one] { $title } importata ({ $n } brano).
       *[other] { $title } importata ({ $n } brani).
    }
playlist-exported = { $title } esportata in { $path }
playlist-imported-swapped = { $title } importata (brani: { $n }, video sostituiti con la versione brano: { $swapped }).

## Home

quick-picks = Scelte rapide
from-library = Dalla tua raccolta
recommended-albums = Album consigliati
more-from = Altro di { $artist }
jump-back-in = Ascolta di nuovo
made-for-you = Creati per te
discovery-link = Scoperte
weekly-mix = Mix settimanale
forgotten = Preferiti dimenticati
track-count =
    { $n ->
        [one] { $n } brano
       *[other] { $n } brani
    }
playlist-sub =
    { $n ->
        [one] Playlist · { $n } brano
       *[other] Playlist · { $n } brani
    }
home-empty-hint = Qui compariranno i brani ascoltati di recente.
home-empty-hint2 = Scrivi nella barra di ricerca qui sopra: i risultati arrivano mentre digiti.
home-album-sub =
    { $n ->
        [one] Album · { $artist } · { $n } brano
       *[other] Album · { $artist } · { $n } brani
    }
discovery-hint-play = Prima ascolta un po' di musica e metti Mi piace.
discovery-hint-like = Metti Mi piace a un po' di musica per riempire questa sezione.
weekly-empty = Mix settimanale: niente da mettere in coda.
forgotten-empty = Preferiti dimenticati: niente da mettere in coda.
quick-empty = Scelte rapide: ancora niente da mettere in coda.

## Search page

search-hint-empty = Scrivi qualcosa nella barra di ricerca per trovare musica.
search-hint-short = Scrivi qualcosa nella barra di ricerca qui sopra: i risultati arrivano mentre digiti.
searching-short = Ricerca…
searching-for = Ricerca di “{ $q }” su YouTube Music…
suggest-hint = Risultati principali: Invio per tutti i risultati
link-hint = Dal tuo link: Invio per riprodurre
link-hint-open = Dal tuo link: Invio per aprire
link-songs =
    { $n ->
        [one] { $n } brano
       *[other] { $n } brani
    }
playlist-sub-detail = Playlist · { $detail }
artist-search-hint = Artisti: Invio per aprire il primo
link-not-found = Nessun risultato per questo link
no-results = Nessun risultato trovato
no-songs-for = Nessun brano per “{ $q }”.
no-albums-for = Nessun album per “{ $q }”.
no-artists-for = Nessun artista per “{ $q }”.
no-playlists-for = Nessuna playlist per “{ $q }”.
top-result = Risultato principale
artist-label = Artista
album-label = Album
playlist-label = Playlist
playlist-meta =
    { $n ->
        [one] { $n } brano · { $time }
       *[other] { $n } brani · { $time }
    }
playlist-unavailable-one = Un altro brano di questa playlist su YouTube Music non è disponibile: il suo video è stato reso privato o rimosso. Rimuovilo su YouTube Music.
playlist-unavailable-other = Altri { $n } brani di questa playlist su YouTube Music non sono disponibili: i loro video sono stati resi privati o rimossi. Rimuovili su YouTube Music.
track-song = Brano
track-video = Video
filter-all = Tutti
filter-songs = Brani
filter-albums = Album
filter-artists = Artisti
filter-playlists = Playlist
filter-videos = Video
filter-community-playlists = Playlist della community
filter-featured-playlists = Playlist in primo piano
album-sub = Album · { $artist }
album-sub-year = Album · { $artist } · { $year }
playlist-sub-full = Playlist · { $author } · { $detail }
type-to-search = Scrivi qualcosa per cercare su YouTube Music.
loading-playlist = Caricamento della playlist { $label }…
search-results-label = Risultati di ricerca
result-gone = Questo risultato non c'è più: cerca di nuovo.

## Artist, album & playlist pages

popular = Popolari
albums-section = Album
loading-album-songs = Caricamento dei brani dell'album…
shelf-more = Altro
artist-songs-albums = Brani: { $songs } · Album: { $albums } · { $total }
artist-queue-label = Artista { $name }
album-queue-label = Album { $title }
playlist-queue-label = Playlist { $title }
album-song-meta =
    { $n ->
        [one] { $artist } · { $n } brano · { $time }
       *[other] { $artist } · { $n } brani · { $time }
    }
album-song-meta-year =
    { $n ->
        [one] { $artist } · { $year } · { $n } brano · { $time }
       *[other] { $artist } · { $year } · { $n } brani · { $time }
    }
playlist-not-found = Playlist non trovata: { $id }
playlist-not-found-plain = Playlist non trovata.
album-not-cached = L'album { $album } non è più nella cache.
album-gone = Quell'album non è più nella cache.
section-empty = Ancora niente qui.

## Lyrics & radio pages

lyrics-for = { $title } · testo
instrumental = [Strumentale]
no-lyrics = Ancora nessun testo per questo brano.
loading-lyrics = Caricamento del testo ({ $provider })
no-track-selected = Nessuna selezione: scegli un brano per vederne il testo.

## History page

history-title = Cronologia
history-plays =
    { $total ->
        [one] { $total } riproduzione
       *[other] { $total } riproduzioni
    }
history-songs =
    { $total ->
        [one] { $total } brano · YouTube Music
       *[other] { $total } brani · YouTube Music
    }
history-matches =
    { $total ->
        [one] { $total } risultato
       *[other] { $total } risultati
    }
history-today = Oggi
history-yesterday = Ieri
history-this-week = Questa settimana
history-this-month = Questo mese
history-last-week = Settimana scorsa
history-older = { $month } { $year }

## Time & greeting

greeting-morning = Buongiorno
greeting-day = Buon pomeriggio
greeting-evening = Buonasera
greeting-night = Buonanotte
sync-never = mai
sync-just-now = poco fa
sync-m = { $n } min fa
sync-h = { $n } h fa
sync-d = { $n } g fa
month-1 = gennaio
month-2 = febbraio
month-3 = marzo
month-4 = aprile
month-5 = maggio
month-6 = giugno
month-7 = luglio
month-8 = agosto
month-9 = settembre
month-10 = ottobre
month-11 = novembre
month-12 = dicembre

## Queue panel & player bar

queue-tab = Coda
now-playing = In riproduzione
mini-player = Mini player
mini-open = Apri
mini-close = Chiudi
np-song = Brano
np-video = Video
video-fullscreen = Schermo intero
video-exit-fullscreen = Esci da schermo intero
video-pip = Picture in picture
video-pip-back = Torna all'app
video-pip-title = Video
video-in-pip = In riproduzione in picture in picture
video-play-here = Riproduci qui
video-quality = Qualità
nothing-queued = Coda vuota
up-next = A seguire
autoplay = Riproduzione automatica
clear-queue = Svuota coda ({ $n })
save-queue = Salva come playlist
save-queue-songs =
    { $n ->
        [one] { $n } brano dalla coda
       *[other] { $n } brani dalla coda
    }
save-queue-cta = Salva
save-queue-empty = La coda è vuota, niente da salvare.
save-queue-include-autoplay = Includi riproduzione automatica
save-queue-is-playlist = Questa coda è già una playlist.
nothing-playing = Nessuna riproduzione in corso
volume = Volume { $pct }%
volume-muted = Volume { $pct }% (disattivato)
repeat-off = disattivato
repeat-all = tutti
repeat-one = uno

## Dialogs

signout-title = Uscire?
signout-body = Cancella la sessione salvata su questo dispositivo. La tua raccolta locale resta com'è.
sign-out = Esci
stay-signed-in = Resta connesso
delete-playlist-title = Eliminare questa playlist?
delete-playlist-body =
    { $n ->
        [one] { $title } ({ $n } brano) verrà rimossa dalla tua raccolta. L'operazione non può essere annullata.
       *[other] { $title } ({ $n } brani) verrà rimossa dalla tua raccolta. L'operazione non può essere annullata.
    }
keep-playlist = Mantieni playlist
import-choice-title = Hai già una raccolta qui
import-choice-body = Su questo dispositivo ci sono preferiti ({ $favorites }) e playlist ({ $playlists }). I preferiti di YouTube Music sostituiscono quelli locali e le modifiche in attesa di sincronizzazione vengono scartate.
import-choice-keep = Mantieni le mie playlist
import-choice-keep-hint = Mantieni: le playlist restano. Quelle non presenti nel tuo account restano solo su questo dispositivo.
import-choice-fresh = Ricomincia da zero
import-choice-fresh-hint = Ricomincia da zero: elimina le playlist qui, poi importa le tue.
import-choice-cancel = Annulla
playlist-synced = Sincronizzata con YouTube Music
playlist-synced-offline = Su YouTube Music · accedi per sincronizzare
playlist-uploading = Caricamento su YouTube Music…
playlist-local = Solo su questo dispositivo
upload-playlist = Carica su YouTube Music
stop-playlist-sync = Interrompi sincronizzazione
playlist-sync-stopped = { $title } ora è solo su questo dispositivo. La copia su YouTube Music resta invariata.
upload-needs-signin = Caricamento non riuscito: prima accedi.
uploading-playlist = Caricamento di { $title } su YouTube Music…
enable-scrobbling = Attiva lo scrobbling
scrobble-lb-placeholder = Token ListenBrainz…

## Settings

settings-title = Impostazioni
settings-search-placeholder = Cerca nelle impostazioni
settings-no-match = Nessuna impostazione corrisponde a "{ $query }".
account-not-signed-in = Accesso non effettuato
language-section = Lingua
playback-section = Riproduzione
appearance-section = Aspetto
display-font = Carattere (attivo dopo il riavvio)
stale-font-note = Quella famiglia non è più installata: il testo usa un carattere di riserva finché non ne scegli un'altra.
relaunch-to-apply = Riavvia ora per applicare
interface-scale = Scala dell'interfaccia: { $pct }%
scale-hint = Ridimensiona insieme testo e controlli.
theme-label = Tema
theme-system = Segui il sistema
theme-light-pick = Tema in modalità chiara
theme-dark-pick = Tema in modalità scura
theme-import = Importa tema
theme-open-folder = Apri cartella dei temi
theme-reload = Ricarica temi
theme-hint = I temi sono file .toml o .json (o skin Winamp .wsz) nella cartella dei temi. Copiane uno per crearne uno tuo.
theme-failures = Caricamento non riuscito per alcuni file del tema:
theme-import-failed = Importazione del tema non riuscita: { $reason }
theme-folder-failed = Impossibile aprire la cartella dei temi.
accent-from-art = Colore di accento dalla copertina
window-backdrop = Sfondo della finestra
window-backdrop-off = Disattivato
window-backdrop-unsupported = Richiede Windows 11 versione 22H2 o successiva.
skin-resize-hint = Trascina l'angolo in basso a destra del mini player Winamp per ridimensionarlo.
skin-unreadable = Impossibile leggere la skin Winamp di questo tema: il mini player mantiene il suo aspetto abituale.
theme-font-restart = Riavvia yutu-mux per usare il carattere di questo tema.
theme-warnings = Ignorato nel file di questo tema:
animations-section = Animazioni
enable-animations = Attiva animazioni
animation-duration = Durata animazioni: { $ms } ms
connections-section = Connessioni
lyrics-section = Testi
lyrics-back-to-autoscroll = Torna allo scorrimento automatico
lyrics-romaji = Mostra il romaji sotto i testi giapponesi
lyrics-romaji-tooltip = Il romaji viene generato automaticamente, quindi può contenere errori.
lyrics-romaji-hint = Scarica una sola volta un dizionario giapponese (circa 46 MB).
lyrics-romaji-preparing = Configurazione del dizionario giapponese…
lyrics-romaji-failed = Impossibile configurare il romaji. Controlla la connessione, poi disattivalo e riattivalo per riprovare.
np-tab-comments = Commenti
np-tab-related = Correlati
np-lyrics-provider = Fornitore dei testi
np-romaji = Romaji
np-lyrics-size = Dimensione del testo
np-karaoke = Karaoke
np-karaoke-vocals = Voce
np-karaoke-lead = Solo voce principale
np-karaoke-downloading = Download { $pct }%
np-karaoke-preparing = Preparazione…
np-karaoke-failed = Avvio non riuscito, riattiva per riprovare
lyrics-translate = Traduci il testo
lyrics-translate-default = Lingua di traduzione predefinita
lyrics-translate-app-language = Lingua dell’app ({ $lang })
lyrics-translate-default-pick = Predefinita ({ $lang })
lyrics-translate-offline = Traduzione non disponibile: Google Traduttore non è raggiungibile. Nuovo tentativo tra un minuto.
lyrics-translate-refused = Traduzione non disponibile: Google Traduttore ha rifiutato la richiesta (spesso troppe richieste). Nuovo tentativo tra un minuto.
lyrics-translate-unreadable = Traduzione non disponibile: la risposta di Google Traduttore non è leggibile. Nuovo tentativo tra un minuto.
np-translate = Traduci
np-translate-language = Traduci in
comments-loading = Caricamento dei commenti…
comments-none = Nessun commento per questo brano
comments-error = Commenti non disponibili
comments-more = Mostra altri commenti
comment-replies = { $n ->
    [one] { $n } risposta
   *[other] { $n } risposte
}
related-loading = Caricamento della musica correlata…
related-none = Niente di correlato per questo brano
related-error = Musica correlata non disponibile
up-next-empty = Niente a seguire
cookie-section-title = Account
signed-in-cookies = Accesso eseguito a YouTube Music
sign-in-google = Accedi con Google
sign-in-explainer = Apre la pagina di accesso di Google in una finestra dedicata. La password va solo a Google.
sign-in-unavailable = La finestra di accesso non è installata. Reinstalla yutu-mux per accedere.
sign-in-window-title = Accedi a YouTube Music
sign-in-waiting = Completa l'accesso nella finestra di Google…
session-revoked = Verifica della sessione non riuscita: Google ti ha disconnesso. Accedi di nuovo nelle Impostazioni.
sync-section-title = Sincronizza modifiche dal web
sync-now = Sincronizza ora
auto-sync-label = Sincronizzazione automatica ogni 15 min
report-plays-label = Aggiungi gli ascolti alla mia cronologia di YouTube Music
report-plays-hint = I brani ascoltati per 30 secondi contano su YouTube Music: cronologia, consigli e il tuo riepilogo annuale.
last-sync = Ultima sincronizzazione: { $ago }
needs-innertube-sync = La sincronizzazione richiede `--features innertube`.
needs-innertube-import = L'accesso richiede `--features innertube`.
needs-innertube-playlists = Le playlist richiedono `--features innertube`.
needs-innertube-radio = La radio richiede `--features innertube`.
needs-innertube-search-offline = La ricerca reale richiede `--features innertube` (build offline).
needs-update-check = Il controllo aggiornamenti richiede `--features update`.
ready-status = Pronto: cerca musica.

## About (Settings)

about-section = Informazioni
about-version = Versione { $version }
about-license = Licenza MIT: software libero, vedi LICENSE.
about-source = Codice sorgente su GitHub
about-notices = Carattere incluso: Adwaita Sans (OFL-1.1). Icone: Lucide (ISC).
about-backend = La riproduzione usa la libmpv di sistema (GPL-2.0); la build solo rodio è priva di GPL.
check-for-updates = Controlla aggiornamenti
checking-for-updates = Controllo degli aggiornamenti…
update-available = Nuova versione { $tag } disponibile, leggi qui le novità.
update-title = Nuova versione disponibile
update-and-restart = Aggiorna e riavvia
omit-version = Salta questa versione
update-later = Aggiorna più tardi
update-progress = Download dell'aggiornamento… { $pct }%
update-progress-unknown = Download dell'aggiornamento…
update-installing = Installazione dell'aggiornamento…
update-no-build = Nessun aggiornamento disponibile per questa piattaforma.
up-to-date = Aggiornato ({ $version }).

## Equalizer (Settings)

enable-custom-eq = Attiva EQ personalizzato
eq-preamp = Preamplificazione: { $db } dB
eq-needs-mpv = L'EQ richiede il backend mpv: installa libmpv / ricompila con --features mpv.
eq-no-device = EQ: nessun dispositivo audio.
eq-saved = EQ: { $name } (salvato; attiva l'EQ per sentirlo)
eq-preset-invalid = Preset EQ non valido: { $e }.
eq-preset-unknown = Preset EQ sconosciuto: { $name }.
eq-adjusting = EQ: { $name } (regolazione…)
eq-no-device-name = EQ: { $name } (nessun dispositivo audio)
eq-active = EQ: { $name } (attivo su { $backend })
eq-failed = EQ: { $name } (salvato; { $e })
eq-off-no-device = EQ disattivato (nessun dispositivo audio)
eq-off-skipped = EQ disattivato (escluso su { $backend })
eq-off-failed = EQ disattivato (salvato; { $e })

## Volume leveling (Settings)

volume-leveling = Livella il volume tra i brani
volume-leveling-hint = Riproduce ogni brano a un volume simile.
karaoke-cpu = Esegui il karaoke sulla CPU
karaoke-cpu-hint = Usa più memoria della GPU.
karaoke-gpu-failed = La GPU non è riuscita a eseguire il karaoke, quindi lo fa la CPU.
hide-explicit-label = Nascondi brani espliciti
hide-explicit-hint = I brani contrassegnati con E spariscono da ricerca, album, artisti, playlist e riproduzione automatica.
downloaded-playlist-label = Mostra la playlist “Downloads”
downloaded-playlist-hint = Tutti i brani scaricati in una playlist.
download-folder = Cartella dei download
open-folder = Apri
change-folder = Cambia
default-folder = Usa predefinita
moving-downloads = Spostamento dei download…
download-folder-missing = Questa cartella non è disponibile al momento.
download-videos = Scarica i video
download-videos-hint = Salva anche il video musicale dei brani che ne hanno uno.
storage-used = Spazio usato
hide-downloads = Nascondi elenco
remove-all-downloads = Rimuovi tutto
remove-all-videos = Rimuovi tutti i video
remove-all-downloads-ask = Rimuovere tutti i download da questo dispositivo?
remove-all-videos-ask = Rimuovere tutti i video scaricati da questo dispositivo?
remove-word = Rimuovi
downloads-progress = Download di { $done } su { $total }
downloads-saved = Salvata su questo dispositivo
discord-presence-label = Mostra su Discord
discord-presence-hint = Il brano in riproduzione appare sul tuo profilo Discord.
log-volume-label = Volume logaritmico
log-volume-hint = I passi del volume seguono la percezione dell'orecchio, per un controllo più fine a basso volume.
leveling-on = Livellamento del volume attivo
leveling-off = Livellamento del volume disattivato
leveling-saved = Livellamento del volume salvato (richiede il backend mpv)
leveling-failed = Livellamento del volume non riuscito: { $e }
karaoke-saved = Karaoke salvato (serve il backend mpv per applicarlo)
karaoke-unavailable = Il karaoke non è disponibile su questo sistema
karaoke-failed = Karaoke non riuscito: { $e }

## Debug panel (debug-panel feature only)

error-section-title = Errori di riproduzione recenti
no-errors = Nessun errore registrato.
cache-section-title = Cache in memoria (tutte limitate)
cache-census = copertine { $art } · catalogo { $catalog } · testi { $lyrics } · URL stream { $urls } · cronologia { $history } · ricerche { $searches }

## Statuses - playback (status bar, debug-panel builds only)

playing-line = In riproduzione: { $title } · { $artist }.
paused-line = In pausa: { $title } · { $artist }.
paused-word = In pausa.
resumed-word = Ripresa.
stopped-word = Interrotta.
loading-track = Caricamento di { $title } · { $artist }…
stream-no-device = Stream pronto, ma nessun dispositivo audio.
stream-fetched-no-device = Stream { $video_id } scaricato, ma nessun dispositivo audio.
fetching-lyrics = Recupero del testo ({ $provider }).
fetching-info = Recupero delle informazioni per { $id }…
no-audio-device = Nessun dispositivo audio.
repeat-line = Ripeti: { $mode }.
desktop-repeat = Ripeti: { $mode } (desktop).
desktop-paused = In pausa (desktop).
desktop-resumed = Ripresa (desktop).
desktop-stopped = Interrotta (desktop).

## Statuses - queue & playlists (status bar, debug-panel builds only)

queued-tracks =
    { $n ->
        [one] { $label }: { $n } brano in coda.
       *[other] { $label }: { $n } brani in coda.
    }
nothing-to-queue = { $label }: niente da mettere in coda.
nothing-to-play = { $label }: niente da riprodurre.
nothing-to-play-yet = { $label }: ancora niente da riprodurre.
no-track-at = Nessun brano all'indice { $i }.
no-autoplay-at = Niente all'indice { $i } della riproduzione automatica.
queue-next = Successivo in coda: { $title } · { $artist }.
queued-confirm = Aggiunto alla coda: { $title } · { $artist }.
queued-confirm-press = Aggiunto alla coda: { $title } · { $artist } (premi play).
removed-from-queue = { $id } rimosso dalla coda.
not-in-queue = Non in coda: { $id }.
removed-from-autoplay = { $title } rimosso dalla riproduzione automatica.
moved-to-autoplay = { $title } spostato nella riproduzione automatica.
queue-reordered = Coda riordinata.
playlist-reordered = Playlist riordinata.
playlist-nothing-to-queue = Playlist { $title }: niente da mettere in coda.
playlist-queued =
    { $n ->
        [one] Playlist { $title }: { $n } brano in coda.
       *[other] Playlist { $title }: { $n } brani in coda.
    }
playlist-nothing-playable = Playlist { $label }: niente di riproducibile.
playlist-detail-error = Playlist { $label } ({ $id }): { $e }.
playlist-created = Playlist { $title } creata ({ $id }).
already-in-favorites = Già nei Preferiti: { $title }.
added-to-favorites = { $title } aggiunto ai Preferiti.
added-favorite = Aggiunto ai preferiti: { $id }.
added-favorite-fetching = Aggiunto ai preferiti: { $id } (recupero informazioni…).
removed-favorite = Rimosso dai preferiti: { $id }.
track-not-in-favorites = { $id } non è nei Preferiti.
removed-track-favorites = { $id } rimosso dai Preferiti.
removed-track-playlist = { $id } rimosso da { $title }.
playlist-readonly = La playlist { $id } è predefinita (sola lettura) o mancante.
already-in-playlist = Già in { $list }: { $title }.
added-to-playlist = { $title } aggiunto a { $list }.
album-added-to-playlist =
    { $n ->
        [one] { $n } brano di { $title } aggiunto a { $list }.
       *[other] { $n } brani di { $title } aggiunti a { $list }.
    }
favorites-locked = I Preferiti sono predefiniti e non possono essere eliminati.
playlist-locked = La playlist { $id } è predefinita e non può essere eliminata.
deleted-playlist = Playlist { $id } eliminata.
renamed-playlist = Playlist rinominata in { $title }.
playlist-name-empty = Il nome della playlist è vuoto.
no-album-for = Nessun album per { $title } · { $artist }.
undislike-removed = { $id } può di nuovo essere consigliato.
disliked = { $id } non verrà più consigliato.
starting-mix = Avvio del mix per { $title } · { $artist }…
mix-no-results = Mix (da { $seed }): nessun risultato.
scrobbled-to = Scrobbling inviato a { $target }.
restored-songs =
    { $n ->
        [one] Ripristinato { $n } brano salvato.
       *[other] Ripristinati { $n } brani salvati.
    }

## Statuses - import & sync (status bar, debug-panel builds only)

importing-title = Importazione della raccolta
importing-library = Importazione della raccolta…
importing-tracks = Importazione della raccolta…
import-progress-songs = { $shown }/{ $expected } brani
import-progress-songs-simple =
    { $shown ->
        [one] { $shown } brano
       *[other] { $shown } brani
    }
import-progress-detail = { $songs } · Mi piace: { $liked } · playlist { $done }/{ $total }
import-progress-reading = Brani: { $shown } · Mi piace: { $liked } · lettura della raccolta…
import-done-line =
    { $n ->
        [one] { $head }: { $n } brano in raccolta (Mi piace: { $m }).
       *[other] { $head }: { $n } brani in raccolta (Mi piace: { $m }).
    }
import-fetching-line =
    { $n ->
        [one] { $head }: { $n } brano (Mi piace: { $m }), recupero di { $total } playlist…
       *[other] { $head }: { $n } brani (Mi piace: { $m }), recupero di { $total } playlist…
    }
import-done-lists =
    { $songs ->
        [one] { $head } completata: { $songs } brano (Mi piace: { $liked }), { $total } playlist.
       *[other] { $head } completata: { $songs } brani (Mi piace: { $liked }), { $total } playlist.
    }
playlist-fetch-progress =
    { $n ->
        [one] Playlist '{ $title }' completata ({ $n } brano) - { $done }/{ $total }.
       *[other] Playlist '{ $title }' completata ({ $n } brani) - { $done }/{ $total }.
    }
cookie-session-lost = La sessione è scaduta: accedi di nuovo nelle Impostazioni.
cookie-cleared = Sessione cookie cancellata.
created-on-youtube = { $title } creata su YouTube ({ $server_id }): elenco locale rimosso.
created-synced = Playlist { $title } creata (sincronizzata con YouTube).
import-head-cookie = Importazione cookie
import-head-signin = Accesso
import-head-library = Importazione
import-head-sync = Sincronizzazione
sync-needs-signin = La sincronizzazione richiede l'accesso (cookie o Google).
relaunch-cancelled = Riavvio annullato: non è stato possibile salvare la sessione.

## Statuses - sign-in & misc (status bar, debug-panel builds only)

google-device-code = Richiesta di un codice dispositivo a Google…
google-signin-first = Premi prima “Accedi con Google”.
checking-approval = Verifica dell'approvazione…
signed-in-importing = Accesso eseguito: importazione della raccolta…
signed-out-token = Disconnesso (file del token rimosso).
google-signin-needed = Accedi prima con Google.
reading-library = Lettura della raccolta + connessione a YouTube Music…

## Errors (status bar, shown in all builds)

# Lowercase words, comma separated: every failure message below (and
# every other failure line) contains one, no info line does. Release
# builds show only status lines that contain one.
failure-markers = non riusc, error, impossibile
fail-search = Ricerca non riuscita
fail-mix = Mix non riuscito
fail-sync = Sincronizzazione non riuscita
fail-signout = Uscita non riuscita
fail-export = Esportazione di { $title } non riuscita
fail-download = Download di { $title } non riuscito
fail-download-folder = Modifica della cartella dei download non riuscita
fail-remove-download = Rimozione del download non riuscita: fa parte di { $title }
fail-signin = Accesso non riuscito
fail-check = Verifica non riuscita
fail-hint-rate-limited = YouTube sta limitando questa rete, riprova tra qualche minuto
fail-update-check = Controllo aggiornamenti non riuscito
fail-update-download = Download dell'aggiornamento non riuscito
fail-update-install = Installazione dell'aggiornamento non riuscita
fail-update-restart = Riavvio per l'aggiornamento non riuscito
fail-live-top = Caricamento dei brani più ascoltati non riuscito
fail-artist-shelves = Caricamento della pagina dell'artista non riuscito
fail-live-album = Caricamento dei brani dell'album non riuscito
fail-live-playlist = Caricamento dei brani della playlist non riuscito
fail-artist-lookup = Ricerca dell'artista non riuscita
fail-album-lookup = Ricerca dell'album non riuscita
fail-scrobble-save = Salvataggio delle credenziali di scrobbling non riuscito
fail-scrobble-target = Scrobbling su { $target } non riuscito
fail-playback = Riproduzione di { $title } non riuscita
fail-playback-tail = Riproduzione di { $title } non riuscita (fine della coda)
fail-youtube-op = YouTube: { $what } su { $track } non riuscito (salvato in locale)
fail-created-local = { $title } creata in locale (sincronizzazione con YouTube non riuscita)
fail-kept-locally = { $detail } (salvato in locale)
import-failed-cookie = Importazione cookie non riuscita
import-failed-signin = Accesso non riuscito
import-failed-library = Importazione della raccolta non riuscita
import-failed-sync = Sincronizzazione non riuscita
verb-like = mi piace
verb-unlike = rimuovi mi piace
verb-dont-recommend = non consigliare
verb-clear-dislike = annulla non consigliare
stream-retrying = Stream non riuscito, nuovo tentativo ({ $attempt }/{ $max })…
stream-skipped = { $title } saltato: stream non riuscito { $max } volte.
lyrics-failed = Caricamento del testo non riuscito: { $e }
import-done-lists-errors =
    { $songs ->
        [one] { $head } completata con errori: { $songs } brano (Mi piace: { $liked }), playlist { $done }/{ $total }.
       *[other] { $head } completata con errori: { $songs } brani (Mi piace: { $liked }), playlist { $done }/{ $total }.
    }
playlist-fetch-failed = Playlist '{ $title }' non riuscita ({ $e }) - { $done }/{ $total }.

## Cast (player bar cast button and device picker)

cast-to-device = Riproduci su un altoparlante
cast-experimental = La trasmissione è sperimentale: alcuni altoparlanti potrebbero non funzionare ancora o richiedere un'eccezione nel firewall.
cast-this-computer = Questo computer
cast-hint = Altoparlanti Google Cast (Chromecast, Nest) e DLNA (Sonos, smart TV) su questa rete.
cast-searching = Ricerca di altoparlanti…
cast-none-found = Nessun altoparlante trovato. Verifica che siano sulla stessa rete Wi-Fi.
cast-search-again = Cerca ancora
cast-connecting = Connessione in corso…
cast-playing-on = In riproduzione su { $name }
cast-eq-note = L'equalizzatore è disattivato durante la trasmissione (l'audio viene riprodotto dall'altoparlante).
cast-connect-failed = Trasmissione a { $name } non riuscita
cast-lost = Trasmissione a { $name } non riuscita: connessione persa, in pausa qui
cast-play-failed = Trasmissione non riuscita: { $name } non può riprodurre questo brano

## Recognize song (search bar listen button and its dialog)

recognize-song = Riconosci brano
recognize-this-computer = Questo computer
recognize-microphone = Microfono
recognize-hint-system = Riproduci il brano in un'altra app (una scheda del browser, un video) e lascialo in riproduzione.
recognize-hint-mic = Tieni il microfono vicino alla musica.
recognize-listen = Ascolta
recognize-listen-again = Ascolta di nuovo
recognize-listening = In ascolto…
recognize-paused-note = La tua musica è in pausa durante l'ascolto.
recognize-stop = Interrompi
recognize-no-match = Nessuna corrispondenza
recognize-no-match-hint = Riprova con il brano a un volume un po' più alto, o da un altro punto del brano.
recognize-unsupported-system = Qui questo computer non può registrare il proprio audio. Su Linux installa pulseaudio-utils (parec) o pipewire, oppure usa il microfono.
recognize-unsupported-mic = Qui non è possibile registrare dal microfono. Verifica che l'app abbia il permesso di usarlo.
recognize-no-device = Nessun dispositivo audio da cui registrare.
recognize-nothing-playing = Sembra che non ci sia nulla in riproduzione. Avvia il brano, poi ascolta di nuovo.
recognize-nothing-heard = Il microfono non ha sentito nulla. Avvicinati alla musica, poi ascolta di nuovo.
recognize-offline = Impossibile raggiungere il servizio di riconoscimento. Controlla la connessione.
recognize-rate-limited = Troppi tentativi. Attendi { $secs } s e ascolta di nuovo.
recognize-recorder-failed = La registrazione si è interrotta inaspettatamente. Ascolta di nuovo per riprovare.
recognize-privacy = Viene inviata solo un'impronta del suono, mai la registrazione.

## Info dialogs (song, album and artist menus) and the lyrics credits

song-info = Informazioni sul brano
album-info = Informazioni sull'album
artist-info = Informazioni sull'artista
info-credits = Riconoscimenti
info-loading = Caricamento dei dettagli…
info-no-credits = YouTube Music non indica riconoscimenti per questo brano.
info-no-details = YouTube Music non ha dettagli per questo elemento.
explore-failed = Impossibile caricare questa pagina. Controlla la connessione.
info-failed = Impossibile caricare i dettagli. Controlla la connessione.
info-album = Album
info-artist = Artista
info-length = Durata
info-plays = Riproduzioni
info-audio = Audio
info-type = Tipo
info-type-song = Brano
info-type-video = Video musicale
info-explicit = Esplicito
info-release = Uscita
info-tracks = Brani
info-audience = Pubblico
info-views = Visualizzazioni
info-subscribers = Iscritti
info-about = Informazioni

## Keyboard shortcuts (Settings)

shortcuts-section = Scorciatoie da tastiera
shortcuts-help = Fai clic su una scorciatoia, poi premi i nuovi tasti. Backspace la cancella.
shortcut-press = Premi i tasti…
shortcut-not-set = Non impostato
shortcut-reset-all = Ripristina tutte le scorciatoie
shortcut-play-pause = Riproduci / pausa
shortcut-next = Brano successivo
shortcut-prev = Brano precedente
shortcut-seek-forward = Avanti di 5 secondi
shortcut-seek-back = Indietro di 5 secondi
shortcut-seek-percent = Vai al { $pct }%
shortcut-volume-up = Alza il volume
shortcut-volume-down = Abbassa il volume
shortcut-mute = Disattiva / riattiva audio
shortcut-shuffle = Casuale
shortcut-repeat = Ripeti
shortcut-like = Aggiungi ai preferiti
shortcut-search = Cerca
shortcut-fullscreen = Player a schermo intero
shortcut-mini-player = Mini player
shortcut-settings = Impostazioni
shortcut-back = Indietro
shortcut-forward = Avanti
shortcut-scale-up = Interfaccia più grande
shortcut-scale-down = Interfaccia più piccola
shortcut-scale-reset = Ripristina dimensione
shortcut-find = Cerca in questa pagina

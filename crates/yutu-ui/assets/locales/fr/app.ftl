## Common actions

play-all = Tout lire
play-now = Lire maintenant
play-next = Lire ensuite
play-label = Lire
shuffle-label = Aléatoire
shuffle-play = Lecture aléatoire
mix-pill-label = Lancer un mix
playing-from = Lecture à partir de
mix-of = Mix de { $title } - { $artist }
radio-of = Radio de { $title } - { $artist }
start-mix = Lancer un mix
add-to-queue = Ajouter à la file d’attente
remove-from-queue = Supprimer de la file d’attente
move-to-autoplay = Déplacer vers la lecture automatique
show-all = Tout afficher
show-more-older = Afficher plus ({ $n } plus anciens)
show-more-count = Afficher plus ({ $n })
go-to-album = Accéder à l’album
go-to-artist = Accéder à l’artiste
copy-link = Copier le lien
download = Télécharger
remove-download = Supprimer le téléchargement
link-copied = Lien copié
subscribe = S’abonner
subscribed = Abonné
fail-subscribe = Échec de l’abonnement à { $name }
fail-unsubscribe = Échec du désabonnement de { $name }
fail-hide-artist = Échec du masquage de { $name } dans les recommandations
fail-unhide-artist = Échec de la réactivation des recommandations pour { $name }
fail-remove-search-history = Échec de la suppression de { $query } de l’historique des recherches
lyrics-menu = Paroles
add-to-favorites = Ajouter aux favoris
remove-from-favorites = Retirer des favoris
dont-recommend = Ne pas recommander
recommend-again = Recommander à nouveau
delete-playlist = Supprimer la playlist
rename-playlist = Renommer la playlist
export-playlist-csv = Exporter en CSV
rename-playlist-title = Renommer la playlist
rename-playlist-save = Enregistrer
rename-playlist-cancel = Annuler
rename-playlist-placeholder = Nouveau nom…
done-button = Terminé
add-to-playlist = Ajouter à une playlist
save-search = Rechercher des playlists
save-no-match = Aucune playlist ne correspond à « { $query } »

## Navigation & sidebar

nav-home = Accueil
nav-explore = Explorer
nav-search = Rechercher
nav-history = Historique
nav-library = Bibliothèque
downloads-tab = Téléchargements
sort-recent = Activité récente
sort-az = De A à Z
sort-za = De Z à A
library-empty = Rien ici pour l’instant.
downloads-empty = Aucun téléchargement pour l’instant.
search-placeholder = Rechercher sur YouTube Music…
history-filter-placeholder = Rechercher dans l’historique…
playlist-filter-placeholder = Rechercher dans la playlist…
no-playlists-sidebar = Aucune playlist pour l’instant : créez-en une dans la barre latérale.
no-playlists-above = Aucune playlist pour l’instant : créez-en une ci-dessus.
no-playlists-menu = Aucune playlist pour l’instant : créez-en une dans la barre latérale.


## Text field edit menu

edit-cut = Couper
edit-copy = Copier
edit-paste = Coller
edit-select-all = Tout sélectionner

## New playlist dialog

new-playlist = Nouvelle playlist
new-playlist-tab-create = Créer
new-playlist-tab-import = Importer depuis un lien
new-playlist-title-label = Titre
new-playlist-description-label = Description
new-playlist-link-label = Lien de la playlist
new-playlist-title-placeholder = Ma playlist
new-playlist-title-optional = Par défaut, le nom d’origine
new-playlist-description-placeholder = Facultatif
new-playlist-visibility = Visibilité
privacy-public = Publique
privacy-unlisted = Non répertoriée
privacy-private = Privée
new-playlist-local-hint = Enregistrée sur cet appareil. Connectez-vous pour la créer aussi sur YouTube Music.
new-playlist-link-placeholder = Collez un lien de playlist
new-playlist-import-hint = Les titres sont recherchés sur YouTube Music, en privilégiant les versions audio plutôt que les clips.
new-playlist-create = Créer
new-playlist-import = Importer
new-playlist-importing = Importation…
new-playlist-progress = Progression { $done }/{ $total }
import-summary-spotify-cap = Les liens Spotify n’importent que les { $n } premiers titres. Pour la playlist entière, exportez-la en CSV (par exemple avec Exportify) et importez le fichier.
import-summary-partial = Seuls { $got } titres sur { $total } ont pu être lus dans la playlist.
import-summary-more = et { $n } de plus
import-summary-missing =
    { $n ->
        [one] { $n } titre introuvable sur YouTube Music :
       *[other] { $n } titres introuvables sur YouTube Music :
    }
import-summary-added =
    { $added ->
        [one] { $added } titre sur { $total } ajouté.
       *[other] { $added } titres sur { $total } ajoutés.
    }
import-summary-repeats =
    { $n ->
        [one] { $n } titre en double ignoré.
       *[other] { $n } titres en double ignorés.
    }
import-summary-title = { $title } importée
new-playlist-none-found = Aucun des titres n’a été trouvé sur YouTube Music.
new-playlist-file-failed = Impossible de lire ce fichier. Utilisez un export CSV avec des colonnes titre et artiste.
new-playlist-import-failed-from = Impossible de lire cette playlist { $platform }. Vérifiez qu’elle est publique, ou importez plutôt un export CSV.
new-playlist-choose-file = Choisir un fichier CSV
new-playlist-link-tooltip = Collez un lien de playlist YouTube Music, Spotify, Apple Music ou Deezer. Vous pouvez aussi choisir un fichier d’export CSV.
new-playlist-cancel = Annuler
new-playlist-bad-link = Ce n’est pas un lien de playlist YouTube Music, Spotify, Apple Music ou Deezer.
new-playlist-import-failed = Impossible de lire cette playlist. Vérifiez le lien, ou connectez-vous pour les playlists privées.
new-playlist-import-empty = Cette playlist ne contient aucun titre lisible.
new-playlist-imported-title = Playlist importée
playlist-imported =
    { $n ->
        [one] { $title } importée ({ $n } titre).
       *[other] { $title } importée ({ $n } titres).
    }
playlist-exported = { $title } exportée vers { $path }
playlist-imported-swapped = { $title } importée ({ $n } titres, { $swapped } vidéos remplacées par leur version audio).

## Home

quick-picks = Sélection rapide
from-library = De votre bibliothèque
recommended-albums = Albums recommandés
more-from = Plus de { $artist }
jump-back-in = Réécouter
made-for-you = Conçu pour vous
discovery-link = Découverte
weekly-mix = Mix de la semaine
forgotten = Favoris oubliés
track-count =
    { $n ->
        [one] { $n } titre
       *[other] { $n } titres
    }
playlist-sub =
    { $n ->
        [one] Playlist · { $n } titre
       *[other] Playlist · { $n } titres
    }
home-empty-hint = Vos écoutes récentes apparaîtront ici.
home-empty-hint2 = Saisissez votre recherche dans la barre ci-dessus : les résultats s’affichent au fil de la saisie.
home-album-sub =
    { $n ->
        [one] Album · { $artist } · { $n } titre
       *[other] Album · { $artist } · { $n } titres
    }
discovery-hint-play = Commencez par écouter et aimer quelques titres.
discovery-hint-like = Aimez quelques titres pour remplir cette section.
weekly-empty = Mix de la semaine : rien à ajouter à la file.
forgotten-empty = Favoris oubliés : rien à ajouter à la file.
quick-empty = Sélection rapide : rien à ajouter à la file pour l’instant.

## Search page

search-hint-empty = Saisissez quelque chose dans la barre de recherche pour trouver de la musique.
search-hint-short = Saisissez quelque chose dans la barre de recherche ci-dessus : les résultats s’affichent au fil de la saisie.
searching-short = Recherche…
searching-for = Recherche de « { $q } » sur YouTube Music…
suggest-hint = Meilleurs résultats : Entrée pour tous les résultats
link-hint = Depuis votre lien : Entrée pour lire
link-hint-open = Depuis votre lien : Entrée pour ouvrir
link-songs =
    { $n ->
        [one] { $n } titre
       *[other] { $n } titres
    }
playlist-sub-detail = Playlist · { $detail }
artist-search-hint = Artistes : Entrée pour ouvrir le premier
link-not-found = Aucun résultat pour ce lien
no-results = Aucun résultat trouvé
no-songs-for = Aucun titre pour « { $q } ».
no-albums-for = Aucun album pour « { $q } ».
no-artists-for = Aucun artiste pour « { $q } ».
no-playlists-for = Aucune playlist pour « { $q } ».
top-result = Meilleur résultat
artist-label = Artiste
album-label = Album
playlist-label = Playlist
playlist-meta =
    { $n ->
        [one] { $n } titre · { $time }
       *[other] { $n } titres · { $time }
    }
playlist-unavailable-one = 1 autre titre de cette playlist sur YouTube Music n’est pas disponible : sa vidéo a été rendue privée ou supprimée. Retirez-le sur YouTube Music.
playlist-unavailable-other = { $n } autres titres de cette playlist sur YouTube Music ne sont pas disponibles : leurs vidéos ont été rendues privées ou supprimées. Retirez-les sur YouTube Music.
track-song = Titre
track-video = Vidéo
filter-all = Tout
filter-songs = Titres
filter-albums = Albums
filter-artists = Artistes
filter-playlists = Playlists
filter-videos = Vidéos
filter-community-playlists = Playlists de la communauté
filter-featured-playlists = Sélection de playlists
album-sub = Album · { $artist }
album-sub-year = Album · { $artist } · { $year }
playlist-sub-full = Playlist · { $author } · { $detail }
type-to-search = Saisissez quelque chose pour rechercher sur YouTube Music.
loading-playlist = Chargement de la playlist { $label }…
search-results-label = Résultats de recherche
result-gone = Ce résultat n’existe plus : relancez la recherche.

## Artist, album & playlist pages

popular = Populaires
albums-section = Albums
loading-album-songs = Chargement des titres de l’album…
shelf-more = Plus
artist-songs-albums = { $songs } titres · { $albums } albums · { $total }
artist-queue-label = Artiste { $name }
album-queue-label = Album { $title }
playlist-queue-label = Playlist { $title }
album-song-meta =
    { $n ->
        [one] { $artist } · { $n } titre · { $time }
       *[other] { $artist } · { $n } titres · { $time }
    }
album-song-meta-year =
    { $n ->
        [one] { $artist } · { $year } · { $n } titre · { $time }
       *[other] { $artist } · { $year } · { $n } titres · { $time }
    }
playlist-not-found = Playlist introuvable : { $id }
playlist-not-found-plain = Playlist introuvable.
album-not-cached = L’album { $album } n’est plus en cache.
album-gone = Cet album n’est plus en cache.
section-empty = Rien ici pour l’instant.

## Lyrics & radio pages

lyrics-for = { $title } · paroles
instrumental = [Instrumental]
no-lyrics = Pas encore de paroles pour ce titre.
loading-lyrics = Chargement des paroles ({ $provider })
no-track-selected = Aucune sélection : choisissez un titre pour voir ses paroles.

## History page

history-title = Historique
history-plays =
    { $total ->
        [one] { $total } écoute
       *[other] { $total } écoutes
    }
history-songs =
    { $total ->
        [one] { $total } titre · YouTube Music
       *[other] { $total } titres · YouTube Music
    }
history-matches =
    { $total ->
        [one] { $total } résultat
       *[other] { $total } résultats
    }
history-today = Aujourd’hui
history-yesterday = Hier
history-this-week = Cette semaine
history-this-month = Ce mois-ci
history-last-week = La semaine dernière
history-older = { $month } { $year }

## Time & greeting

greeting-morning = Bonjour
greeting-day = Bon après-midi
greeting-evening = Bonsoir
greeting-night = Bonne nuit
sync-never = jamais
sync-just-now = à l’instant
sync-m = il y a { $n } min
sync-h = il y a { $n } h
sync-d = il y a { $n } j
month-1 = janvier
month-2 = février
month-3 = mars
month-4 = avril
month-5 = mai
month-6 = juin
month-7 = juillet
month-8 = août
month-9 = septembre
month-10 = octobre
month-11 = novembre
month-12 = décembre

## Queue panel & player bar

queue-tab = File d’attente
now-playing = En cours de lecture
mini-player = Mini-lecteur
mini-open = Ouvrir
mini-close = Fermer
np-song = Titre
np-video = Vidéo
video-fullscreen = Plein écran
video-exit-fullscreen = Quitter le plein écran
video-pip = Picture-in-picture
video-pip-back = Revenir à l’application
video-pip-title = Vidéo
video-in-pip = Lecture en picture-in-picture
video-play-here = Lire ici
video-quality = Qualité
nothing-queued = File d’attente vide
up-next = À suivre
autoplay = Lecture automatique
clear-queue = Vider la file ({ $n })
save-queue = Enregistrer comme playlist
save-queue-songs =
    { $n ->
        [one] { $n } titre de la file d’attente
       *[other] { $n } titres de la file d’attente
    }
save-queue-cta = Enregistrer
save-queue-empty = Rien à enregistrer dans la file d’attente.
save-queue-include-autoplay = Inclure la lecture automatique
save-queue-is-playlist = Cette file d’attente est déjà une playlist.
nothing-playing = Aucune lecture en cours
volume = Volume { $pct } %
volume-muted = Volume { $pct } % (coupé)
repeat-off = désactivée
repeat-all = tout
repeat-one = un titre

## Dialogs

signout-title = Se déconnecter ?
signout-body = Supprime la session enregistrée sur cet appareil. Votre bibliothèque locale est conservée.
sign-out = Se déconnecter
stay-signed-in = Rester connecté
delete-playlist-title = Supprimer cette playlist ?
delete-playlist-body = { $title } ({ $n } titres) sera retirée de votre bibliothèque. Cette action est irréversible.
keep-playlist = Conserver la playlist
import-choice-title = Vous avez déjà une bibliothèque ici
import-choice-body = Cet appareil contient { $favorites } favoris et { $playlists } playlists. Vos favoris YouTube Music remplacent ceux de l’appareil, et les modifications en attente de synchronisation sont abandonnées.
import-choice-keep = Conserver mes playlists
import-choice-keep-hint = Conserver : les playlists restent. Celles absentes de votre compte restent uniquement sur cet appareil.
import-choice-fresh = Repartir de zéro
import-choice-fresh-hint = Repartir de zéro : supprime les playlists d’ici, puis importe les vôtres.
import-choice-cancel = Annuler
playlist-synced = Synchronisée avec YouTube Music
playlist-synced-offline = Sur YouTube Music · connectez-vous pour synchroniser
playlist-uploading = Envoi vers YouTube Music…
playlist-local = Uniquement sur cet appareil
upload-playlist = Envoyer vers YouTube Music
stop-playlist-sync = Arrêter la synchronisation
playlist-sync-stopped = { $title } n’existe plus que sur cet appareil. La copie YouTube Music reste intacte.
upload-needs-signin = Échec de l’envoi : connectez-vous d’abord.
uploading-playlist = Envoi de { $title } vers YouTube Music…
enable-scrobbling = Activer le scrobbling
scrobble-lb-placeholder = Jeton ListenBrainz…

## Settings

settings-title = Paramètres
settings-search-placeholder = Rechercher dans les paramètres
settings-no-match = Aucun paramètre ne correspond à « { $query } ».
account-not-signed-in = Non connecté
language-section = Langue
playback-section = Lecture
appearance-section = Apparence
display-font = Police d’affichage (prise en compte au redémarrage)
stale-font-note = Cette famille de polices n’est plus installée : le texte utilise une police de secours jusqu’à ce que vous en choisissiez une autre.
relaunch-to-apply = Redémarrer maintenant pour appliquer
interface-scale = Échelle de l’interface : { $pct } %
scale-hint = Met à l’échelle le texte et les commandes ensemble.
theme-label = Thème
theme-system = Suivre le système
theme-light-pick = Thème en mode clair
theme-dark-pick = Thème en mode sombre
theme-import = Importer un thème
theme-open-folder = Ouvrir le dossier des thèmes
theme-reload = Recharger les thèmes
theme-hint = Les thèmes sont des fichiers .toml ou .json (ou des skins Winamp .wsz) dans le dossier des thèmes. Copiez-en un pour créer le vôtre.
theme-failures = Certains fichiers de thème n’ont pas pu être utilisés :
theme-import-failed = Échec de l’importation du thème : { $reason }
theme-folder-failed = Échec de l’ouverture du dossier des thèmes.
accent-from-art = Couleur d’accent tirée de la pochette
window-backdrop = Arrière-plan de la fenêtre
window-backdrop-off = Désactivé
window-backdrop-unsupported = Nécessite Windows 11 version 22H2 ou ultérieure.
skin-resize-hint = Faites glisser le coin inférieur droit du mini-lecteur Winamp pour le redimensionner.
skin-unreadable = Impossible de lire le skin Winamp de ce thème : le mini-lecteur garde son apparence habituelle.
theme-font-restart = Redémarrez yutu-mux pour utiliser la police de ce thème.
theme-warnings = Ignoré dans le fichier de ce thème :
animations-section = Animations
enable-animations = Activer les animations
animation-duration = Durée des animations : { $ms } ms
connections-section = Connexions
lyrics-section = Paroles
lyrics-back-to-autoscroll = Revenir au défilement auto
lyrics-romaji = Afficher le romaji sous les paroles japonaises
lyrics-romaji-tooltip = Le romaji est généré automatiquement et peut donc contenir des erreurs.
lyrics-romaji-hint = Télécharge une seule fois un dictionnaire japonais (environ 46 Mo).
lyrics-romaji-preparing = Installation du dictionnaire japonais…
lyrics-romaji-failed = Impossible d’installer le romaji. Vérifiez votre connexion, puis désactivez et réactivez l’option pour réessayer.
np-tab-comments = Commentaires
np-tab-related = Similaires
np-lyrics-provider = Source des paroles
np-romaji = Romaji
np-lyrics-size = Taille des paroles
np-karaoke = Karaoké
np-karaoke-vocals = Voix
np-karaoke-lead = Voix principale seule
np-karaoke-downloading = Téléchargement { $pct } %
np-karaoke-preparing = Préparation…
np-karaoke-failed = Échec du démarrage, réactivez pour réessayer
lyrics-translate = Traduire les paroles
lyrics-translate-default = Langue de traduction par défaut
lyrics-translate-app-language = Langue de l’app ({ $lang })
lyrics-translate-default-pick = Par défaut ({ $lang })
lyrics-translate-offline = Traduction indisponible : Google Traduction est injoignable. Nouvel essai dans une minute.
lyrics-translate-refused = Traduction indisponible : Google Traduction a refusé la demande (souvent trop de demandes). Nouvel essai dans une minute.
lyrics-translate-unreadable = Traduction indisponible : la réponse de Google Traduction est illisible. Nouvel essai dans une minute.
np-translate = Traduire
np-translate-language = Traduire en
comments-loading = Chargement des commentaires…
comments-none = Aucun commentaire pour ce titre
comments-error = Impossible de charger les commentaires
comments-more = Afficher plus de commentaires
comment-replies = { $n ->
    [one] { $n } réponse
   *[other] { $n } réponses
}
related-loading = Chargement de la musique similaire…
related-none = Rien de similaire pour ce titre
related-error = Impossible de charger la musique similaire
up-next-empty = Rien à suivre
cookie-section-title = Compte
signed-in-cookies = Connecté à YouTube Music
sign-in-google = Se connecter avec Google
sign-in-explainer = Ouvre la page de connexion Google dans sa propre fenêtre. Votre mot de passe n’est envoyé qu’à Google.
sign-in-unavailable = La fenêtre de connexion n’est pas installée. Réinstallez yutu-mux pour vous connecter.
sign-in-window-title = Se connecter à YouTube Music
sign-in-waiting = Terminez la connexion dans la fenêtre Google…
session-revoked = Échec de la vérification de la session : Google vous a déconnecté. Reconnectez-vous dans les Paramètres.
sync-section-title = Synchroniser les modifications web
sync-now = Synchroniser maintenant
auto-sync-label = Synchronisation auto toutes les 15 min
report-plays-label = Ajouter les écoutes à mon historique YouTube Music
report-plays-hint = Les titres écoutés pendant 30 secondes comptent sur YouTube Music : historique, recommandations et votre récap annuel.
last-sync = Dernière synchronisation : { $ago }
needs-innertube-sync = La synchronisation nécessite `--features innertube`.
needs-innertube-import = La connexion nécessite `--features innertube`.
needs-innertube-playlists = Les playlists nécessitent `--features innertube`.
needs-innertube-radio = La radio nécessite `--features innertube`.
needs-innertube-search-offline = La vraie recherche nécessite `--features innertube` (version hors ligne).
needs-update-check = La recherche de mises à jour nécessite `--features update`.
ready-status = Prêt : recherchez de la musique.

## About (Settings)

about-section = À propos
about-version = Version { $version }
about-license = Licence MIT : logiciel libre, voir LICENSE.
about-source = Code source sur GitHub
about-notices = Police incluse : Adwaita Sans (OFL-1.1). Icônes : Lucide (ISC).
about-backend = La lecture utilise la libmpv du système (GPL-2.0) ; la version rodio seule est libre de GPL.
check-for-updates = Rechercher des mises à jour
checking-for-updates = Recherche de mises à jour…
update-available = Nouvelle version { $tag } disponible, consultez le journal des modifications ici.
update-title = Nouvelle version disponible
update-and-restart = Mettre à jour et redémarrer
omit-version = Ignorer cette version
update-later = Plus tard
update-progress = Téléchargement de la mise à jour… { $pct } %
update-progress-unknown = Téléchargement de la mise à jour…
update-installing = Installation de la mise à jour…
update-no-build = Aucune mise à jour disponible pour cette plateforme.
up-to-date = À jour ({ $version }).

## Equalizer (Settings)

enable-custom-eq = Activer l’égaliseur personnalisé
eq-preamp = Préampli : { $db } dB
eq-needs-mpv = L’égaliseur nécessite le moteur mpv : installez libmpv / recompilez avec --features mpv.
eq-no-device = Égaliseur : aucun périphérique audio.
eq-saved = Égaliseur : { $name } (conservé ; activez l’égaliseur pour l’entendre)
eq-preset-invalid = Préréglage d’égaliseur non valide : { $e }.
eq-preset-unknown = Préréglage d’égaliseur inconnu : { $name }.
eq-adjusting = Égaliseur : { $name } (réglage…)
eq-no-device-name = Égaliseur : { $name } (aucun périphérique audio)
eq-active = Égaliseur : { $name } (actif sur { $backend })
eq-failed = Égaliseur : { $name } (enregistré ; { $e })
eq-off-no-device = Égaliseur désactivé (aucun périphérique audio)
eq-off-skipped = Égaliseur désactivé (contourné sur { $backend })
eq-off-failed = Égaliseur désactivé (enregistré ; { $e })

## Volume leveling (Settings)

volume-leveling = Égaliser le volume entre les titres
volume-leveling-hint = Lit chaque titre à un niveau sonore similaire.
karaoke-cpu = Exécuter le karaoké sur le CPU
karaoke-cpu-hint = Utilise plus de mémoire que le GPU.
karaoke-gpu-failed = Le GPU n'a pas pu exécuter le karaoké, le CPU prend le relais.
hide-explicit-label = Masquer les titres explicites
hide-explicit-hint = Les titres marqués E disparaissent de la recherche, des albums, des artistes, des playlists et de la lecture automatique.
downloaded-playlist-label = Afficher la playlist « Downloads »
downloaded-playlist-hint = Tous les titres téléchargés dans une playlist.
download-folder = Dossier de téléchargement
open-folder = Ouvrir
change-folder = Modifier
default-folder = Dossier par défaut
moving-downloads = Déplacement des téléchargements…
download-folder-missing = Ce dossier n’est pas disponible pour le moment.
download-videos = Télécharger les vidéos
download-videos-hint = Enregistre aussi le clip des titres qui en ont un.
storage-used = Espace utilisé
hide-downloads = Masquer la liste
remove-all-downloads = Tout supprimer
remove-all-videos = Supprimer toutes les vidéos
remove-all-downloads-ask = Supprimer tous les téléchargements de cet appareil ?
remove-all-videos-ask = Supprimer toutes les vidéos téléchargées de cet appareil ?
remove-word = Supprimer
downloads-progress = Téléchargement : { $done } sur { $total }
downloads-saved = Enregistrée sur cet appareil
discord-presence-label = Afficher sur Discord
discord-presence-hint = Le titre en cours apparaît sur votre profil Discord.
log-volume-label = Volume logarithmique
log-volume-hint = Les paliers de volume suivent la perception de l’oreille, pour un réglage plus fin à bas niveau.
leveling-on = Normalisation du volume activée
leveling-off = Normalisation du volume désactivée
leveling-saved = Normalisation du volume enregistrée (nécessite le moteur mpv pour s’appliquer)
leveling-failed = Échec de la normalisation du volume : { $e }
karaoke-saved = Karaoké enregistré (nécessite le moteur mpv pour s'appliquer)
karaoke-unavailable = Le karaoké n'est pas disponible sur ce système
karaoke-failed = Échec du karaoké : { $e }

## Debug panel (debug-panel feature only)

error-section-title = Erreurs de lecture récentes
no-errors = Aucune erreur enregistrée.
cache-section-title = Caches mémoire (tous plafonnés)
cache-census = pochettes { $art } · catalogue { $catalog } · paroles { $lyrics } · URL de flux { $urls } · historique { $history } · recherches { $searches }

## Statuses - playback (status bar, debug-panel builds only)

playing-line = Lecture : { $title } · { $artist }.
paused-line = En pause : { $title } · { $artist }.
paused-word = En pause.
resumed-word = Reprise.
stopped-word = Arrêté.
loading-track = Chargement de { $title } · { $artist }…
stream-no-device = Flux prêt, mais aucun périphérique audio.
stream-fetched-no-device = Flux { $video_id } récupéré, mais aucun périphérique audio.
fetching-lyrics = Récupération des paroles ({ $provider }).
fetching-info = Récupération des infos de { $id }…
no-audio-device = Aucun périphérique audio.
repeat-line = Répéter : { $mode }.
desktop-repeat = Répéter : { $mode } (bureau).
desktop-paused = En pause (bureau).
desktop-resumed = Reprise (bureau).
desktop-stopped = Arrêté (bureau).

## Statuses - queue & playlists (status bar, debug-panel builds only)

queued-tracks =
    { $n ->
        [one] { $label } : { $n } titre ajouté à la file.
       *[other] { $label } : { $n } titres ajoutés à la file.
    }
nothing-to-queue = { $label } : rien à ajouter à la file.
nothing-to-play = { $label } : rien à lire.
nothing-to-play-yet = { $label } : rien à lire pour l’instant.
no-track-at = Aucun titre à l’index { $i }.
no-autoplay-at = Rien à l’index { $i } de la lecture automatique.
queue-next = Lu ensuite : { $title } · { $artist }.
queued-confirm = Ajouté à la file d’attente : { $title } · { $artist }.
queued-confirm-press = Ajouté à la file d’attente : { $title } · { $artist } (appuyez sur lecture).
removed-from-queue = { $id } supprimé de la file d’attente.
not-in-queue = Absent de la file d’attente : { $id }.
removed-from-autoplay = { $title } supprimé de la lecture automatique.
moved-to-autoplay = { $title } déplacé vers la lecture automatique.
queue-reordered = File d’attente réorganisée.
playlist-reordered = Playlist réorganisée.
playlist-nothing-to-queue = Playlist { $title } : rien à ajouter à la file.
playlist-queued =
    { $n ->
        [one] Playlist { $title } : { $n } titre ajouté à la file.
       *[other] Playlist { $title } : { $n } titres ajoutés à la file.
    }
playlist-nothing-playable = Playlist { $label } : aucun titre lisible.
playlist-detail-error = Playlist { $label } ({ $id }) : { $e }.
playlist-created = Playlist { $title } créée ({ $id }).
already-in-favorites = Déjà dans les favoris : { $title }.
added-to-favorites = { $title } ajouté aux favoris.
added-favorite = Ajouté aux favoris : { $id }.
added-favorite-fetching = Ajouté aux favoris : { $id } (récupération des infos…).
removed-favorite = Retiré des favoris : { $id }.
track-not-in-favorites = { $id } n’est pas dans les favoris.
removed-track-favorites = { $id } retiré des favoris.
removed-track-playlist = { $id } retiré de { $title }.
playlist-readonly = La playlist { $id } est intégrée (lecture seule) ou introuvable.
already-in-playlist = Déjà dans { $list } : { $title }.
added-to-playlist = { $title } ajouté à { $list }.
album-added-to-playlist =
    { $n ->
        [one] { $n } titre de { $title } ajouté à { $list }.
       *[other] { $n } titres de { $title } ajoutés à { $list }.
    }
favorites-locked = Les favoris sont intégrés et ne peuvent pas être supprimés.
playlist-locked = La playlist { $id } est intégrée et ne peut pas être supprimée.
deleted-playlist = Playlist { $id } supprimée.
renamed-playlist = Playlist renommée en { $title }.
playlist-name-empty = Le nom de la playlist est vide.
no-album-for = Aucun album pour { $title } · { $artist }.
undislike-removed = « Ne pas recommander » retiré pour { $id }.
disliked = { $id } ne sera plus recommandé.
starting-mix = Lancement du mix pour { $title } · { $artist }…
mix-no-results = Mix (source { $seed }) : aucun résultat.
scrobbled-to = Scrobblé vers { $target }.
restored-songs =
    { $n ->
        [one] { $n } titre enregistré restauré.
       *[other] { $n } titres enregistrés restaurés.
    }

## Statuses - import & sync (status bar, debug-panel builds only)

importing-title = Importation de votre bibliothèque
importing-library = Importation de votre bibliothèque…
importing-tracks = Importation de votre bibliothèque…
import-progress-songs = { $shown }/{ $expected } titres
import-progress-songs-simple = { $shown } titres
import-progress-detail = { $songs } · { $liked } aimés · { $done }/{ $total } playlists
import-progress-reading = { $shown } titres · { $liked } aimés · lecture de la bibliothèque…
import-done-line = { $head } : { $n } titres dans la bibliothèque ({ $m } aimés).
import-fetching-line = { $head } : { $n } titres ({ $m } aimés), récupération de { $total } playlists…
import-done-lists = { $head } terminé : { $songs } titres ({ $liked } aimés), { $total } playlists.
playlist-fetch-progress = Playlist '{ $title }' terminée ({ $n } titres) - { $done }/{ $total }.
cookie-session-lost = Votre session a expiré : reconnectez-vous dans les Paramètres.
cookie-cleared = Session de cookies supprimée.
created-on-youtube = { $title } créée sur YouTube ({ $server_id }) : liste locale supprimée.
created-synced = Playlist { $title } créée (synchronisée avec YouTube).
import-head-cookie = Importation des cookies
import-head-signin = Connexion
import-head-library = Importation
import-head-sync = Synchronisation
sync-needs-signin = La synchronisation nécessite une connexion (cookies ou Google).
relaunch-cancelled = Redémarrage annulé : impossible d’enregistrer la session.

## Statuses - sign-in & misc (status bar, debug-panel builds only)

google-device-code = Demande d’un code d’appareil à Google…
google-signin-first = Appuyez d’abord sur « Se connecter avec Google ».
checking-approval = Vérification de l’autorisation…
signed-in-importing = Connecté : importation de votre bibliothèque…
signed-out-token = Déconnecté (fichier de jeton supprimé).
google-signin-needed = Connectez-vous d’abord avec Google.
reading-library = Lecture de la bibliothèque + connexion à YouTube Music…

## Errors (status bar, shown in all builds)

# Lowercase words, comma separated: every failure message below (and
# every other failure line) contains one, no info line does. Release
# builds show only status lines that contain one.
failure-markers = échec
fail-search = Échec de la recherche
fail-mix = Échec du mix
fail-sync = Échec de la synchronisation
fail-signout = Échec de la déconnexion
fail-export = Échec de l’exportation de { $title }
fail-download = Échec du téléchargement de { $title }
fail-download-folder = Échec du changement de dossier de téléchargement
fail-remove-download = Échec de la suppression du téléchargement : il fait partie de { $title }
fail-signin = Échec de la connexion
fail-check = Échec de la vérification
fail-hint-rate-limited = YouTube limite ce réseau, réessayez dans quelques minutes
fail-update-check = Échec de la recherche de mises à jour
fail-update-download = Échec du téléchargement de la mise à jour
fail-update-install = Échec de l’installation de la mise à jour
fail-update-restart = Échec du redémarrage après la mise à jour
fail-live-top = Échec du chargement des titres populaires
fail-artist-shelves = Échec du chargement de la page de l’artiste
fail-live-album = Échec du chargement des titres de l’album
fail-live-playlist = Échec du chargement des titres de la playlist
fail-artist-lookup = Échec de la recherche de l’artiste
fail-album-lookup = Échec de la recherche de l’album
fail-scrobble-save = Échec de l’enregistrement des identifiants de scrobbling
fail-scrobble-target = Échec du scrobbling vers { $target }
fail-playback = Échec de la lecture de { $title }
fail-playback-tail = Échec de la lecture de { $title } (fin de la file d’attente)
fail-youtube-op = Échec de l’action YouTube { $what } sur { $track } (conservé localement)
fail-created-local = { $title } créée localement (échec de la synchronisation YouTube)
fail-kept-locally = { $detail } (conservé localement)
import-failed-cookie = Échec de l’importation des cookies
import-failed-signin = Échec de la connexion
import-failed-library = Échec de l’importation de la bibliothèque
import-failed-sync = Échec de la synchronisation
verb-like = j’aime
verb-unlike = je n’aime plus
verb-dont-recommend = ne pas recommander
verb-clear-dislike = annuler le rejet
stream-retrying = Échec du flux, nouvelle tentative ({ $attempt }/{ $max })…
stream-skipped = { $title } ignoré : { $max } échecs du flux.
lyrics-failed = Échec des paroles : { $e }
import-done-lists-errors = { $head } terminé avec des échecs : { $songs } titres ({ $liked } aimés), { $done }/{ $total } playlists.
playlist-fetch-failed = Échec de la playlist '{ $title }' ({ $e }) - { $done }/{ $total }.

## Cast (player bar cast button and device picker)

cast-to-device = Lire sur une enceinte
cast-experimental = La diffusion est expérimentale : certaines enceintes peuvent ne pas encore fonctionner, ou nécessiter une exception dans le pare-feu.
cast-this-computer = Cet ordinateur
cast-hint = Enceintes Google Cast (Chromecast, Nest) et DLNA (Sonos, téléviseurs connectés) de ce réseau.
cast-searching = Recherche d’enceintes…
cast-none-found = Aucune enceinte trouvée. Vérifiez qu’elles sont sur le même réseau Wi-Fi.
cast-search-again = Rechercher à nouveau
cast-connecting = Connexion en cours…
cast-playing-on = Lecture sur { $name }
cast-eq-note = L’égaliseur est désactivé pendant la diffusion (c’est l’enceinte qui lit l’audio).
cast-connect-failed = Échec de la diffusion sur { $name }
cast-lost = Échec de la diffusion sur { $name } : connexion perdue, mis en pause ici
cast-play-failed = Échec de la diffusion : { $name } n’a pas pu lire ce titre

## Recognize song (search bar listen button and its dialog)

recognize-song = Identifier un titre
recognize-this-computer = Cet ordinateur
recognize-microphone = Micro
recognize-hint-system = Lancez le titre dans une autre application (un onglet de navigateur, une vidéo) et laissez-le jouer.
recognize-hint-mic = Approchez le micro de la musique.
recognize-listen = Écouter
recognize-listen-again = Écouter à nouveau
recognize-listening = Écoute en cours…
recognize-paused-note = Votre musique est en pause pendant l’écoute.
recognize-stop = Arrêter
recognize-no-match = Aucune correspondance
recognize-no-match-hint = Réessayez avec le titre un peu plus fort, ou à partir d’un autre passage.
recognize-unsupported-system = Cet ordinateur ne peut pas enregistrer son propre son ici. Sous Linux, installez pulseaudio-utils (parec) ou pipewire, ou utilisez le micro.
recognize-unsupported-mic = Impossible d’enregistrer le micro ici. Vérifiez que l’application est autorisée à l’utiliser.
recognize-no-device = Aucun périphérique audio à enregistrer.
recognize-nothing-playing = Rien ne semble être en lecture. Lancez le titre, puis écoutez à nouveau.
recognize-nothing-heard = Le micro n’a rien entendu. Rapprochez-vous de la musique, puis écoutez à nouveau.
recognize-offline = Impossible de joindre le service de reconnaissance. Vérifiez la connexion.
recognize-rate-limited = Trop de tentatives. Patientez { $secs } s et écoutez à nouveau.
recognize-recorder-failed = L’enregistrement s’est arrêté de façon inattendue. Écoutez à nouveau pour réessayer.
recognize-privacy = Seule une empreinte du son est envoyée, jamais l’enregistrement.

## Info dialogs (song, album and artist menus) and the lyrics credits

song-info = Infos sur le titre
album-info = Infos sur l’album
artist-info = Infos sur l’artiste
info-credits = Crédits
info-loading = Chargement des détails…
info-no-credits = YouTube Music n’indique aucun crédit pour ce titre.
info-no-details = YouTube Music n’a aucun détail pour cet élément.
explore-failed = Impossible de charger cette page. Vérifiez la connexion.
info-failed = Impossible de charger les détails. Vérifiez la connexion.
info-album = Album
info-artist = Artiste
info-length = Durée
info-plays = Écoutes
info-audio = Audio
info-type = Type
info-type-song = Titre
info-type-video = Clip
info-explicit = Explicite
info-release = Sortie
info-tracks = Titres
info-audience = Audience
info-views = Vues
info-subscribers = Abonnés
info-about = À propos

## Keyboard shortcuts (Settings)

shortcuts-section = Raccourcis clavier
shortcuts-help = Cliquez sur un raccourci, puis appuyez sur les nouvelles touches. Retour arrière l’efface.
shortcut-press = Tapez les touches…
shortcut-not-set = Non défini
shortcut-reset-all = Réinitialiser tous les raccourcis
shortcut-play-pause = Lecture / pause
shortcut-next = Titre suivant
shortcut-prev = Titre précédent
shortcut-seek-forward = Avancer de 5 secondes
shortcut-seek-back = Reculer de 5 secondes
shortcut-seek-percent = Aller à { $pct } %
shortcut-volume-up = Augmenter le volume
shortcut-volume-down = Baisser le volume
shortcut-mute = Couper / rétablir le son
shortcut-shuffle = Aléatoire
shortcut-repeat = Répéter
shortcut-like = Ajouter aux favoris
shortcut-search = Rechercher
shortcut-fullscreen = Lecteur en plein écran
shortcut-mini-player = Mini-lecteur
shortcut-settings = Paramètres
shortcut-back = Précédent
shortcut-forward = Suivant
shortcut-scale-up = Agrandir l’interface
shortcut-scale-down = Réduire l’interface
shortcut-scale-reset = Taille par défaut
shortcut-find = Rechercher dans la page

# Medflix pour Windows

Le logiciel PC de Medflix, écrit en Rust avec [Tauri](https://tauri.app). C'est une « coque » : il affiche le site
https://medflix.ranafoutz.workers.dev et ajoute ce qu'un navigateur ne sait pas faire, comme ouvrir les films dans VLC.

Il remplace l'ancienne version Electron (0.14.0). L'installateur passe d'environ 108 Mo à une dizaine.

## Ce que fait le logiciel

- **Lecture dans Medflix** : un clic sur le bouton de lecture, ou sur l'affiche d'une fiche, lance le film dans la fenêtre
  de Medflix, avec ses propres boutons (pause, avance, langue, sous-titres, volume, reprise là où on s'était arrêté).
  L'image vient du moteur de VLC (libvlc). S'il ne peut pas démarrer, le film s'ouvre dans VLC comme avant.
  Si VLC n'est pas installé, Medflix en prend une copie « portable » sur videolan.org, la vérifie et la garde à jour
  tout seul (un VLC déjà installé n'est jamais touché). En dernier recours, c'est le lecteur Windows qui s'ouvre. Medflix s'efface pendant la lecture dans VLC et revient à la fin.
- **Séries** : épisode précédent ou suivant par les boutons du lecteur (touches P et N), et proposé à la fin d'un épisode.
- **Son régulé** : au choix dans le menu des langues du lecteur (touche R), les voix montent et les explosions baissent.
- **Son depuis le téléphone** : la télécommande du site règle le son général de Windows.
- **Sécurité** : seules les vidéos du dossier choisi sur le PC peuvent être ouvertes. Le site n'est jamais cru sur parole.
- **Dossier des films trouvé tout seul** : au premier lancement, ou si le disque a changé, Medflix cherche les films du
  catalogue sur le PC, dans OneDrive et sur les disques branchés, puis demande juste « C'est bien ça ? ».
- **OneDrive s'il manque** : après une installation à la main (jamais une mise à jour), l'installateur lance
  `medflix.exe --prepare-onedrive`, qui installe OneDrive depuis Microsoft, sans fenêtre. Si l'administrateur du PC
  l'interdit, rien n'est fait. La connexion au compte reste à faire par la personne.
- **Film déplacé** : si le chemin envoyé par le site est faux, Medflix cherche le même nom de fichier dans le dossier
  choisi, sous-dossiers compris, et propose les exemplaires un par un s'il y en a plusieurs.
- **OneDrive** : un film « en ligne uniquement » est d'abord téléchargé, avec l'affiche, une barre de progression
  et le temps restant. Échap ou un clic à côté réduit la grande vue en mini barre. On peut annuler.
- **Profil** : l'écran « Qui regarde ? » s'affiche à chaque lancement (F5 garde le profil choisi).
- **Croix du plein écran** : elle descend du bord haut quand la souris le touche, même pendant une bande-annonce.
- **Liens externes** : ils s'ouvrent dans le navigateur habituel.
- **Une seule fenêtre** : relancer Medflix ramène la fenêtre déjà ouverte.
- **Barre de titre noire** : hors plein écran, une fine barre noire remplace celle de Windows
  (déplacer la fenêtre, Ménage, réduire, agrandir, plein écran, fermer).
- **Doublons à la lecture** : quand un film existe en plusieurs exemplaires, Medflix propose de mettre
  l'autre exemplaire à la corbeille (récupérable).
- **Ménage du dossier** (bouton « Ménage » ou Ctrl+M) : liste les noms de fichiers à nettoyer
  (« The.Matrix.1999.1080p.x264.mkv » → « The Matrix (1999).mkv »), modifiables et à cocher, et les doublons
  probables à mettre à la corbeille. Chaque renommage met aussitôt à jour la fiche du site (résumé, affiche,
  listes, « déjà vu » conservés), sans rescanner. Si le site n'est pas joignable, la mise à jour est faite au
  prochain lancement.

Le dossier des films choisi dans l'ancienne version est repris automatiquement.

## Raccourcis

| Touche | Action |
| --- | --- |
| Échap | Quitter le plein écran (toujours en premier) |
| F11 ou Alt+Entrée | Plein écran / fenêtre |
| F5 ou Ctrl+R | Recharger le site |
| Ctrl+O | Choisir le dossier des films |
| Ctrl+M | Ménage du dossier |
| Ctrl+Q | Quitter |

## Fabrication

L'installateur est fabriqué automatiquement par GitHub (onglet **Actions**) à chaque modification du dossier `app/`.
Ses écrans (ciel noir, astrolabe) sont dans `app/installateur/` : `dessiner.py` les dessine, `ecrans.nsh` les affiche, `modele.nsi` est le modèle de Tauri adapté (à garder en phase avec la version de `@tauri-apps/cli` du workflow).
Il se télécharge en bas de la page de la dernière exécution, dans « Artifacts ».
Une version taguée `v…` est en plus publiée dans **Releases**.

Sur un PC Windows avec Rust et Node :

```
cd app
npm install --global @tauri-apps/cli@^2
cargo test
tauri build
```

Pour essayer sur un vrai Windows sans rien publier : envoyer une branche `essai-…`. Le robot fabrique, teste, et ajoute à la
branche des photos de l'écran (`app/essais/captures`).

## Organisation

- `app/src/main.rs` : fenêtre, lecture, dialogues, téléchargement OneDrive.
- `app/src/film.rs` : lecteur intégré, un processus à part (`medflix.exe --film=…`) ; `app/ui/film.html` : ses boutons.
- `app/src/libvlc.rs` : accès au moteur de VLC, chargé à la demande.
- `app/src/next.rs` : épisode précédent et suivant ; `app/src/sound.rs` : son général de Windows.
- `app/src/paths.rs` : contrôle des liens `vlc://` et des chemins (tests compris).
- `app/src/find.rs` : recherche d'un film par son nom.
- `app/src/cloud.rs` : fichiers OneDrive.
- `app/src/stats.rs` : débit et temps restant.
- `app/src/names.rs` : nettoyage des noms de fichiers (tests compris).
- `app/src/menage.rs` : fenêtre Ménage (renommage, corbeille).
- `app/ui/` : barre de titre et fenêtre Ménage.
- `app/scripts/` : ajouts au site (fiche allégée, barre étoilée, suivi du chargement, raccourcis).
- `app/capabilities/site.json` : ce que le site a le droit de demander au logiciel.

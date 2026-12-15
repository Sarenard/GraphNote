# Rapport de profilage NotesGraph

**Date :** 15 décembre 2026  
**Document source :** `Dessins.notesgraph`  
**Copie de travail :** `/tmp/notesgraph-timing/data/NotesGraph/Dessins.notesgraph`  
**Build mesuré :** profil de test Rust non optimisé (`cargo test`, `opt-level=0`)

## Résumé

Le scénario headless a chargé le dessin réel, ajouté un trait libre, zoomé, déplacé la vue et sauvegardé la copie. Le passage final a pris **13,25 s**. Les deux opérations dominantes sont la sauvegarde (**9,61 s**) et le chargement du document (**1,28 s**). Le rendu des éléments du tableau a totalisé environ **0,40 s** sur huit frames egui simulées.

Ces valeurs repèrent les zones à profiler en premier. Elles ne représentent pas les performances d’un build optimisé : la sauvegarde et le rendu ont été mesurés dans le profil de test non optimisé.

## Préparation et intégrité des données

- Le document original faisait 2 964 091 octets et contenait 3 135 éléments, dont 2 151 dessins.
- Sa copie et son dossier latéral `.assets` (39 fichiers, environ 38 Mo) ont été placés sous `/tmp/notesgraph-timing`.
- Le scénario final a laissé la copie à 2 964 224 octets, avec 3 137 éléments et 2 153 dessins : il contient donc les deux traits ajoutés pendant les deux passes de mesure.
- Le SHA-256 du document original avant et après est identique : `6e16d4e303ae3cfbb2dfc4760567b9226b687e0ce7ae77cb1982c3e8e9937c1f`.
- Les SHA-256 des 39 fichiers annexes originaux sont également tous identiques avant et après.

## Scénarios exécutés

Le canvas a été exercé sans fenêtre native, avec `egui::Context::run` et des événements pointeur injectés dans le vrai code de canvas. Les opérations du document et du stockage ont porté sur la copie du fichier `Dessins`.

| Passe | Opérations | Durée du scénario | Lecture | Trait | Zoom | Déplacement | Sauvegarde |
|---|---|---:|---:|---:|---:|---:|---:|
| 1 | ouverture de la copie, trait libre, sauvegarde | 14,39 s | 1,46 s | 41,21 ms | — | — | 10,30 s |
| 2 | réouverture, second trait libre, zoom, déplacement, sauvegarde | 13,25 s | 1,28 s | 35,81 ms | 45,61 ms | 22,20 ms | 9,61 s |

Les mesures imbriquées se recouvrent et ne doivent pas être additionnées. Le scénario de la seconde passe a rendu le canvas huit fois, pour **407,84 ms** cumulées dans les frames mesurées.

## Détail du profil final

| Scope instrumenté | Appels | Temps cumulé | Maximum par appel |
|---|---:|---:|---:|
| `serialize and write document` | 1 | 9,61 s | 9,61 s |
| `read board document` | 1 | 1,28 s | 1,28 s |
| `paint board items and reuse cache` | 8 | 403,16 ms | 302,82 ms |
| `paint board item` | 4 008 | 185,81 ms | 5,61 ms |
| `report: egui canvas frame` | 8 | 407,84 ms | 304,25 ms |
| `paint raster image` | 32 | 1,29 ms | 0,16 ms |
| `report: random pen stroke` | 1 | 35,81 ms | 35,81 ms |
| `report: zoom canvas` | 1 | 45,61 ms | 45,61 ms |
| `report: pan canvas` | 1 | 22,20 ms | 22,20 ms |

Le tableau affichait 3 136 éléments au début de la seconde passe. Les 4 008 appels de peinture d’élément couvrent les différentes frames du scénario, pas une frame unique.

## Lecture des résultats

1. **Sauvegarde : premier point à investiguer.** Le scope de sauvegarde occupe environ 9,6 s et domine la durée du scénario. Ce scope regroupe validation, sérialisation, compression, écritures et synchronisation disque ; ce profil ne permet pas encore de séparer leur contribution.
2. **Chargement : deuxième point à isoler.** La lecture du document prend environ 1,3 s sur cette copie de 2,9 Mo. Le chargement de l’historique peut s’exécuter en arrière-plan et n’est pas assimilé à la seule lecture du document dans ce chiffre.
3. **Rendu : coût notable sur un tableau déjà rempli.** Le scope tableau/cache atteint 403 ms cumulées sur huit frames, avec un maximum de 303 ms. Les appels unitaires à `paint board item` totalisent 186 ms. Il faut mesurer le comportement en build optimisé et examiner les frames froides/cache séparément avant de choisir une optimisation.
4. **Gestes de navigation : faibles dans cet essai.** Le zoom et le déplacement prennent chacun moins de 50 ms pour tout le scénario simulé.

## Limites de la mesure

- Xvfb n’est pas installé dans cet environnement et le serveur X local ne peut pas être démarré dans le bac à sable. Le geste a donc été exercé au niveau egui, sans compositor, GPU, affichage de fenêtre ni latence d’entrée physique.
- Deux tentatives initiales de fenêtre native ont été faites avant la demande de garder l’essai dans le bac à sable. Une erreur de format dans le fichier de dernier document leur a fait ouvrir le tableau vide temporaire. Après la demande, aucun autre lancement n’a utilisé le bureau ; le scénario mesuré ici est headless. Aucun processus NotesGraph n’est resté actif.
- La compilation a pris 11,54 s pour `cargo build --offline`. La première compilation du test a pris 21,65 s ; sa seconde exécution, déjà compilée, 1,47 s de compilation. Ces coûts ne sont pas inclus dans les temps du scénario.
- Les mesures sont des durées murales du profil de test non optimisé. Elles varient selon le cache disque et l’activité de la machine ; elles servent à classer les pistes, pas à annoncer une latence de production.
- Aucun essai dédié n’a été fait pour OCR, import PDF, export vidéo, presse-papier ou ouverture par boîte de dialogue.

## Piste de suite

Découper le scope de sauvegarde entre validation, chargement/écriture d’historique, sérialisation JSON, compression, synchronisation disque et traitement des assets. Mesurer aussi le premier rendu après ouverture séparément des frames chaudes.

# Partie 2 — build optimisé

**Commande :** `cargo test --release --offline -p notesgraph-application profile_optimized_copy_stroke_zoom_pan_save -- --nocapture`
**Profil :** release optimisé (`Finished release profile [optimized]`)
**Copie isolée :** `/tmp/notesgraph-timing-release/data/NotesGraph/Dessins.notesgraph`

Le scénario est le même qu’à la seconde passe de la partie 1 : ouverture de la copie, un trait libre, zoom, déplacement et sauvegarde. Il a démarré avec 3 135 éléments et s’est terminé avec 3 136. Le test a réussi. Le temps total du test est **4,77 s**, dont **4,7 s** dans les scopes du profiler.

## Mesures optimisées

| Scope instrumenté | Appels | Temps cumulé | Maximum par appel |
|---|---:|---:|---:|
| `serialize and write document` | 1 | 4,16 s | 4,16 s |
| `read board document` | 1 | 215,03 ms | 215,03 ms |
| `paint board items and reuse cache` | 8 | 71,38 ms | 45,86 ms |
| `paint board item` | 4 008 | 35,89 ms | 0,78 ms |
| `report: egui canvas frame` | 8 | 73,22 ms | 46,65 ms |
| `paint raster image` | 32 | 0,29 ms | 0,07 ms |
| `report: random pen stroke` | 1 | 10,42 ms | 10,42 ms |
| `report: zoom canvas` | 1 | 10,98 ms | 10,98 ms |
| `report: pan canvas` | 1 | 5,18 ms | 5,18 ms |

La compilation initiale du profil release a pris **34,26 s**. Elle n’est pas comprise dans la durée du test.

## Comparaison avec le profil non optimisé

Comparaison entre la seconde passe de la partie 1 et ce scénario optimisé :

| Mesure | Non optimisé | Optimisé | Accélération observée |
|---|---:|---:|---:|
| Durée du scénario | 13,25 s | 4,77 s | 2,8× |
| Lecture du document | 1,28 s | 215 ms | 6,0× |
| Écriture du document | 9,61 s | 4,16 s | 2,3× |
| Peinture du tableau/cache | 403,16 ms | 71,38 ms | 5,6× |
| Peinture des éléments | 185,81 ms | 35,89 ms | 5,2× |
| Frames egui mesurées | 407,84 ms | 73,22 ms | 5,6× |
| Trait simulé | 35,81 ms | 10,42 ms | 3,4× |
| Zoom simulé | 45,61 ms | 10,98 ms | 4,2× |
| Déplacement simulé | 22,20 ms | 5,18 ms | 4,3× |

Les ratios sont calculés sur ces deux exécutions. Ils indiquent l’effet de l’optimisation pour ce scénario précis ; ils ne sont pas des garanties de gain pour tous les tableaux ou toutes les machines.

## Interprétation mise à jour

La compilation optimisée accélère nettement le chargement et le rendu sur ce tableau : la peinture du tableau/cache passe d’environ 403 ms à 71 ms pour huit frames simulées. Dans cette première passe, avant l’optimisation du format de sauvegarde de la partie 3, l’écriture restait à 4,16 s.

Le scénario release reste un test headless : il mesure le vrai code de stockage et de canvas avec egui, mais pas le démarrage natif, le compositeur, le GPU ni la présentation de l’image à l’écran.

## Intégrité de la source pendant cette relance

La copie optimisée a été créée à partir du document de la première partie, alors que son hash source et son hash de copie étaient tous deux `6e16d4e303ae3cfbb2dfc4760567b9226b687e0ce7ae77cb1982c3e8e9937c1f`. Le scénario a écrit uniquement dans `/tmp/notesgraph-timing-release`.

Après la création du clone, le fichier source dans `~/.local/share/NotesGraph/Dessins.notesgraph` a changé : son horodatage est passé à 15 décembre 2026 à 13:16:43 et son hash observé ensuite est `5a19b1dc43c5e60af2ec9ed2dabd757ae0b75505efb529e0e34881bc7a5526b5`. La mesure ne l’a pas utilisé comme destination ; ce changement est postérieur au clone et n’est pas attribué au scénario. Je n’ai pas tenté de le restaurer.

# Partie 3 — optimisation de la sauvegarde

La sauvegarde sérialise maintenant le document et l’historique dans des buffers JSON en mémoire, puis écrit ces buffers en gzip avec des blocs DEFLATE stockés. Le format gzip et la lecture des anciens fichiers restent compatibles. Le fsync et le remplacement atomique du tableau sont conservés. Le réglage de l’interface précise désormais que gzip est utilisé sans compression.

Le profil `dev` optimise aussi les crates de stockage, document, tableau, `serde_json` et les bibliothèques gzip/CRC. Cela réduit le temps de sauvegarde en debug sans optimiser le reste de l’application.

## Vérification des objectifs

Mesures de `Storage::flush` sur des copies du document avec son historique, placées sur le système de fichiers du projet :

| Build | Temps de sauvegarde | Objectif | Résultat |
|---|---:|---:|---|
| Release | 191,05 ms | < 333 ms | atteint |
| Debug, crates de sauvegarde optimisées | 631,68 ms | < 1 s | atteint |

La copie avait 3 135 éléments. La sauvegarde modifiait un champ du document et réécrivait son historique existant. Les essais ont réussi. Les sous-scopes release ont mesuré 145,80 ms pour sérialiser l’historique JSON, 36,60 ms pour le JSON du tableau et 3,03 ms pour écrire son flux gzip ; en debug, respectivement 418,40 ms, 193,75 ms et 3,11 ms. Validation et synchronisation sont restées sous la milliseconde chacune.

## Coût en espace

Cette réduction du temps CPU sacrifie le taux de compression. Pour cette copie, le tableau passe d’environ 2,96 Mo à 14,30 Mo et l’historique de 4,70 Mo à 22,18 Mo, soit environ **28,8 Mo supplémentaires** pour cet état. La préférence cochée produit toujours un flux gzip lisible, mais sans compresser les blocs DEFLATE. Décocher la préférence conserve le JSON brut.

## Tests

Les suites existantes de `notesgraph-storage` et `notesgraph-application` passent : **8 + 23 tests**. Les mesures de seuil ont aussi été refaites en release et debug sur des copies locales. Le probe de performance temporaire a été retiré.

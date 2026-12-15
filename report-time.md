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

Refaire ces mesures en build optimisé, puis découper le scope de sauvegarde entre validation, chargement/écriture d’historique, sérialisation JSON, compression, synchronisation disque et traitement des assets. Mesurer aussi le premier rendu après ouverture séparément des frames chaudes.

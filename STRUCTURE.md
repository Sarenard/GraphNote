# Structure de NotesGraph

NotesGraph est un workspace Cargo. Le binaire reste à la racine (`src/main.rs`) ; les bibliothèques de domaine et les composants réutilisables sont dans `crates/`.

## Crates

| Crate | Rôle et fichiers principaux |
| --- | --- |
| `notesgraph-geometry` | Coordonnées exactes, caméra/zoom, projection, découpage et rendu vectoriel/formules. `crates/notesgraph-geometry/src/` |
| `notesgraph-board` | Objets du tableau : traits, notes, remplissages, transformations et découpes. `crates/notesgraph-board/src/board/items/` |
| `notesgraph-media` | Images raster, blocs d’image, pages SVG, aperçus et rendu PDF vers image. `crates/notesgraph-media/src/` |
| `notesgraph-application` | État `NotesGraph`, cycle des frames, gestes, navigation, dialogues et orchestration des workflows. Dépend de l’interface `ApplicationHost` pour les opérations de l’hôte. `crates/notesgraph-application/src/app/` |
| `notesgraph-document` | Modèle versionné, tableaux, historique, presse-papiers, timelapse, visibilité et cache de peinture. `crates/notesgraph-document/src/document/` |
| `notesgraph-storage` | Chargement/sauvegarde atomique, historique compressé et stockage latéral des assets. Dépend du document ; les identifiants et le contexte d’assets partagés sont dans `notesgraph-assets`. |
| `notesgraph-assets` | Identifiants et accès dédupliqué aux PNG latéraux. `crates/notesgraph-assets/src/lib.rs` |
| `notesgraph-imports` | Travailleurs d’arrière-plan, lecture/rendu PDF, dispositions et sources JourneyMap. `crates/notesgraph-imports/src/` |
| `notesgraph-platform` | Adaptateurs natifs : lanceur/icône, dialogues système, sélection de fichiers et événements de stylet Wayland. L’exécutable les relie à `ApplicationHost`. `crates/notesgraph-platform/src/` |
| `notesgraph-profiling` | Scopes chronométrés et rapports agrégés opt-in, partagés entre les crates. Utilisation documentée dans `PROFILING.md`. `crates/notesgraph-profiling/src/` |
| `notesgraph-ui-components` | Éditeurs, rendu du fond du canvas et du timelapse, état/gestes de sélection et redimensionnement, commandes, OCR, presse-papiers, navigation par repères et widgets de timelapse. `crates/notesgraph-ui-components/src/` |

Le flux principal va de la géométrie vers le tableau et les médias, puis le document et l’application. `notesgraph-application` utilise l’interface `ApplicationHost` pour demander les services de l’hôte ; le binaire implémente cette interface avec `notesgraph-platform` et le presse-papiers natif. Le stockage dépend du document ; les identifiants d’assets partagés sont dans `notesgraph-assets`.

## Application

| Fichiers | Rôle |
| --- | --- |
| `crates/notesgraph-application/src/app/application.rs` | État `NotesGraph`, démarrage, cycle d’image et fermeture. |
| `crates/notesgraph-application/src/app/*.rs` | Interactions du canvas, édition, sélection, navigation, fichiers, imports et workflows. |
| `crates/notesgraph-application/src/app/host.rs` | Interface des dialogues, chemins utilisateurs, presse-papiers et événements spécifiques à l’hôte. |
| `src/platform_host.rs` | Implémentation de `ApplicationHost` avec les services natifs du binaire. |
| `src/main.rs` | Lancement eframe et création de l’application avec l’adaptateur natif. |
| `crates/notesgraph-application/src/app/resize_tests.rs`, `wayland_tablet_tests.rs` | Tests d’intégration conservés avec l’état privé de l’application. |

Les tests de bout en bout déplacés hors des crates sont dans `tests/`. Les tests unitaires restent près du code concerné. Les fichiers `mod.rs` servent à déclarer et réexporter les modules.

## Profilage des durées

Lancer `notesgraph --time` pour afficher les scopes instrumentés, ou `notesgraph --time notesgraph-geometry` / `notesgraph --time camera.rs` pour filtrer. Voir `PROFILING.md` pour les formats acceptés, les scopes existants et l’ajout d’instrumentation.

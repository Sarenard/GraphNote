# Profilage des durées

NotesGraph possède un profileur opt-in qui agrège les durées des scopes instrumentés et écrit ses rapports sur stderr. Il sert à repérer les étapes coûteuses avant d’ajouter une instrumentation plus fine ou de lancer un profileur système.

## Utilisation

```text
notesgraph --time
notesgraph --time notesgraph-geometry
notesgraph --time camera.rs
notesgraph --time crates/notesgraph-application/src/app/canvas.rs
notesgraph --time notesgraph-imports cours.pdf
```

`--time` active tous les scopes instrumentés. Un filtre après le flag ou sous la forme `--time=filtre` sélectionne un nom de crate, un chemin/fichier `.rs`, ou une sous-chaîne de crate, module, fichier ou nom de scope. La recherche ignore la casse. Les noms courts comme `geometry`, `storage` et `ui` sont acceptés. Un nom de PDF (`.pdf`) qui suit directement `--time` reste le fichier à ouvrir, sans filtre.

Les rapports arrivent toutes les trois secondes et un dernier rapport est écrit à la fermeture. Chaque ligne donne le nombre d’appels, la part du temps exclusif mesuré, le temps « self » exclusif des scopes enfants chronométrés, le temps total inclusif, la moyenne par appel et le maximum. Les scopes sont triés par temps exclusif, avec les 32 premières lignes affichées. Les durées sont des temps muraux, pas des échantillons CPU ; une attente ou une synchronisation est donc comptée dans la durée. Le travail différé du GPU/compositeur après les appels de rendu n’est pas mesuré.

Sans `--time`, les scopes ne collectent ni statistiques ni verrous. Le rendu peut changer avec le profileur actif ; comparer les mêmes actions dans les mêmes conditions.

## Instrumentation actuelle

Les premiers scopes couvrent le cycle de frame, le canvas, la barre d’outils, la sélection, le rendu et le cache des éléments et images du tableau, la grille, le rendu du timelapse, l’ouverture des tableaux et de leur historique, la copie du snapshot et de l’historique pour autosauvegarde, la validation, la sérialisation JSON, l’écriture des historiques, la vérification d’autosauvegarde et le rendu des pages PDF. Les gros domaines qui n’ont pas encore de scopes apparaîtront seulement via le coût de leurs parents instrumentés.

Pour chronométrer une fonction, ajouter une garde au début :

```rust
let _timing = notesgraph_profiling::time_scope!("nom explicite de l’étape");
```

La garde mesure le corps jusqu’à sa sortie, y compris les retours anticipés et les erreurs. Elle s’agrège par crate, module, fichier et libellé. Les scopes imbriqués permettent de distinguer leur temps inclusif du temps exclusif du parent.

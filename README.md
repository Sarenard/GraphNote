# NotesGraph

NotesGraph est un tableau de prise de notes en Rust. Le tableau s’étend dans toutes les directions et propose un thème clair et un thème sombre.

## Démarrer

Avec Rust 1.88 ou plus récent, lancez `cargo run --locked` depuis le dépôt. Sous Linux, la compilation des boîtes de dialogue nécessite les bibliothèques de développement GTK 3 et `pkg-config`.

## Utiliser le tableau

| Action | Commande |
| --- | --- |
| Déplacer la vue | Maintenir Espace et glisser, ou glisser avec le bouton du milieu ou de droite |
| Zoomer sous le pointeur | Molette ou pincement sur le pavé tactile |
| Revenir au point de départ | **Origine** |
| Écrire | **Texte** ou **LaTeX**, puis cliquer sur le tableau. Exemple de formule `\frac{1}{2} + \sqrt{x}` |
| Modifier une note ou une formule | Double-cliquer dessus avec **Sélection** |
| Dessiner | **Stylo**, puis glisser. Avec **Flèche**, glisser du départ vers la pointe |
| Déplacer plusieurs objets | **Sélection**, puis tracer un rectangle depuis une zone vide et glisser la sélection |
| Ajouter ou retirer un objet de la sélection | Maj + clic. **Suppr** efface la sélection |
| Retrouver un endroit | **Repères** → **+ Ajouter** enregistre la vue et le zoom. Cliquer sur le nom pour y revenir |

## Fichiers de tableau

**Fichier** permet de créer un tableau, d’ouvrir un fichier `.notesgraph`, d’enregistrer le tableau actif ou de l’enregistrer sous un autre nom. Les changements sont aussi enregistrés automatiquement dans le fichier actif.

Au démarrage, NotesGraph ouvre le tableau par défaut. Sous Linux, son chemin est `${XDG_DATA_HOME:-~/.local/share}/NotesGraph/Tableau.notesgraph`. Les autres tableaux restent accessibles depuis **Fichier** → **Ouvrir**.

Un fichier `.notesgraph` est un document JSON versionné contenant les notes, les formules sources, les coordonnées des traits et des flèches, les repères, la vue et le thème. Sa taille dépend du nombre d’objets et de points dessinés. Deux points distants de 10 000 unités occupent autant d’entrées que deux points adjacents.

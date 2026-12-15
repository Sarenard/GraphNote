# NotesGraph

NotesGraph est un tableau de prise de notes en Rust. Le tableau s’étend dans toutes les directions et propose un thème clair et un thème sombre.

## Démarrer

Avec Rust 1.88 ou plus récent, lancez `cargo run --locked` depuis le dépôt.

Sous Linux, NotesGraph enregistre son lanceur et son icône dans le répertoire de données de votre compte. KDE utilise cette association pour afficher le stylo dans la barre des tâches sous Wayland.

## Utiliser le tableau

| Action | Commande |
| --- | --- |
| Déplacer la vue | Maintenir Espace et glisser, ou glisser avec le bouton du milieu ou de droite |
| Zoomer sous le pointeur | Molette ou pincement sur le pavé tactile |
| Zoomer au centre du tableau | Boutons **+** et **−** sur le bord droit, ou glisser vers le haut ou le bas dans la zone **↕** |
| Revenir au point de départ | **Origine** ou **Entrée** |
| Changer le fond du tableau actif | **Fond** → **Grille**, **Blanc** ou **Noir** |
| Choisir l’encre et son opacité | Menu **Encre** ou sélecteur de couleur à côté |
| Choisir ou enregistrer un stylo | Menu **Stylos**. Choisissez **Surligneur**, **Stylo rouge** ou **Enregistrer le stylo actuel…** |
| Écrire | **Texte** ou **LaTeX**, puis cliquer sur le tableau. Exemple de formule `\frac{1}{2} + \sqrt{x}` |
| Modifier une note ou une formule | Double-cliquer dessus avec **Sélection** |
| Dessiner | **Stylo**, puis glisser. Pour une droite, maintenir **Maj** et glisser, ou maintenir **Maj** au clic qui prolonge le dernier trait. Avec **Flèche**, glisser du départ vers la pointe |
| Aligner un trait ou une flèche | Maintenir **Maj** en glissant. À moins de 8° d’un axe, le tracé s’aligne sur l’horizontale ou la verticale |
| Gommer des objets | **Gomme**, puis glisser sur les traits, notes ou autres objets à retirer. Chaque geste peut être annulé en une fois |
| Remplir une zone | Choisir l’encre, puis cliquer avec **Seau** dans un contour fermé visible en entier. Le remplissage se place sous les traits et peut être déplacé ou annulé |
| Régler l’épaisseur du prochain trait | Champ en pixels ou **Ctrl + molette** avec le stylo ou la flèche. L’épaisseur à l’écran est constante au moment du tracé |
| Déplacer plusieurs objets | **Sélection**, puis tracer un rectangle depuis une zone vide et glisser la sélection |
| Ajouter ou retirer un objet de la sélection | Maj + clic. **Suppr** efface la sélection |
| Créer un timelapse d’une sélection | Clic droit sur les objets sélectionnés, puis **Timelapse de la sélection**. Les bornes sont réglées sur les créations du premier et du dernier objet |
| Couper, copier ou coller | **Ctrl+X**, **Ctrl+C** ou **Ctrl+V**, y compris entre fichiers et fenêtres |
| Coller une image du presse-papiers | **Ctrl+V** ou **Édition** → **Coller** sur le tableau |
| Redimensionner une note ou une image | Sélectionner l’objet puis tirer la poignée du coin pour ajuster l’ensemble, ou une poignée de côté pour ajuster une seule dimension |
| Régler les dimensions ou la rotation d’une image | Cliquer sur **Modifier l’image…**, ou double-cliquer sur l’image |
| Retrouver un endroit | **Repères** → **+ Ajouter** enregistre la vue et le zoom. Cliquer sur le nom pour y revenir |
| Replier ou déplier les repères | **›** dans le panneau, **‹** sur le bord droit, ou le bouton **Repères** dans la barre du haut |
| Annuler ou rétablir une modification | **Ctrl+Z** ou **Ctrl+Y**, disponibles aussi dans **Édition** |
| Revenir à une révision, y compris sur une autre branche | **Édition** → **Arbre de l’historique…**, puis double-cliquer sur la révision. La **Liste de l’historique** permet aussi d’y revenir d’un clic |
| Nommer une révision | Dans l’arbre, sélectionner la révision puis cliquer sur **Renommer…**. Effacer le nom rend le libellé d’origine |
| Transformer une zone en note éditable | **OCR**, puis encadrer le texte à reconnaître et valider la transcription |

Avec une souris à deux boutons latéraux, le premier bascule entre **Stylo** et **Gomme** ; le second annule comme **Ctrl+Z**. Sous Linux avec Wayland, la pointe du stylet sert à cliquer et à glisser. Son premier bouton latéral fait un clic droit ; maintenez-le et déplacez le stylet pour déplacer la vue. Le second annule comme **Ctrl+Z**. Choisissez **Stylo** pour dessiner et réglez l’épaisseur dans la barre d’outils.

Les stylos enregistrés mémorisent la couleur, son opacité et l’épaisseur. Ils sont disponibles dans tous les tableaux après redémarrage. Pour actualiser un stylo personnalisé, enregistrez les nouveaux réglages sous son nom et cliquez sur **Mettre à jour**.

L’historique s’applique aux modifications du contenu et aux repères du fichier ouvert, y compris dans ses sous-tableaux. Un trait ou un déplacement groupé compte pour une action. Modifier le tableau après une annulation crée une branche. L’arbre dispose automatiquement les branches et met en évidence le chemin de la révision active. Utilisez **Tout afficher** pour retrouver la vue d’ensemble, puis la molette ou les boutons de zoom pour examiner une branche. Revenir à une révision restaure son contenu et ouvre le tableau associé. La sauvegarde automatique enregistre l’état courant. **Ctrl+Y** reprend la dernière branche empruntée depuis le point de bifurcation. Le fichier conserve l’arbre, la révision active, les branches de rétablissement et les noms de révisions après fermeture.

Dans l’arbre, **void history** efface toutes les révisions du fichier et garde son contenu actuel. **void parallel branches** conserve la révision active, ses ancêtres et la suite accessible par **Ctrl+Y**. Les deux commandes demandent confirmation.

**Fichier → Timelapse…** ouvre l’aperçu de l’historique du tableau actif. La barre avance d’un cran par modification sur la branche courante, y compris les révisions accessibles avec **Ctrl+Y**. Placez le curseur sur la modification voulue et cliquez sur **Début** ou **Fin** pour fixer la borne correspondante. Les nouvelles révisions affichent leur date en UTC. Les anciennes restent consultables avec la même barre.

Cliquez sur **Recadrer…**, tracez un rectangle sur l’aperçu, puis cliquez sur **Appliquer le cadre**. Le même cadrage s’applique à toutes les images de l’export. **Vue entière** reprend la vue du tableau à l’ouverture. La zone des objets sélectionnés est aussi proposée lorsqu’une sélection est active à l’ouverture du timelapse.

Choisissez la cadence et cliquez sur **Exporter en MP4…**. L’encodage utilise FFmpeg avec l’encodeur `libx264`. Le nombre d’images par seconde fixe la vitesse du timelapse, chaque modification occupant une image.

Les notes s’ajustent à la largeur et à la hauteur du texte. Les longues lignes reviennent automatiquement à la ligne. Dans l’éditeur, vous pouvez régler la taille du texte, les dimensions minimales de la carte et les alignements horizontal et vertical. Les couleurs du texte et du fond se règlent indépendamment avec le sélecteur ou les champs rouge, vert, bleu et alpha. Un alpha de 0 rend la couleur transparente, et **Auto** utilise la couleur du thème.

La saisie directe et le collage utilisent **Texte et LaTeX** par défaut. Pour changer ce choix, ouvrez **Édition → Paramètres… → Écriture par défaut**. Les outils **Texte** et **LaTeX** permettent de choisir le mode pour une note précise.

Écrivez du texte avec `Coucou $1+1=2$` ou `Coucou \(1+1=2\)`. Pour une formule sur sa propre ligne, utilisez `\[ … \]`, `$$…$$` ou un environnement comme `align*`. Une formule seule peut être saisie directement, par exemple `\sqrt{\frac{x}{y}}`. L’éditeur d’une note LaTeX propose **Copier le code LaTeX** pour le réutiliser dans Overleaf. NotesGraph compose les formules avec les polices mathématiques de KaTeX et conserve leurs contours vectoriels au zoom.

L’OCR utilise Tesseract installé sur la machine. Il privilégie les modèles français et anglais disponibles (`fra` et `eng`). Vous pouvez corriger le résultat avant de créer la note à côté de la zone sélectionnée. La précision dépend de la lisibilité du texte, en particulier pour l’écriture manuscrite.

Le zoom conserve le point sous le pointeur et les coordonnées restent précises aux fortes magnifications. Vous pouvez dessiner, écrire et créer des repères à ces échelles. Les notes et liens gardent leur échelle de création. Le garde-fou numérique est fixé à un million de doublements dans chaque sens.

**Advanced → Lock dots** fige le niveau actuel de la grille pour ce tableau. Les points restent aux mêmes coordonnées pendant le zoom. Quand ils deviennent trop serrés au dézoom, ils s’estompent. Décochez l’option pour retrouver la grille adaptative.

**Advanced → snap to dot grid** accroche le stylo aux points de la grille du tableau. L’option suit le niveau visible ou celui de **Lock dots**. Maintenez **Maj** et glissez pour tirer un segment droit entre deux points.

Le texte et les formules restent définis par leurs contours. Au zoom, NotesGraph redessine ces contours à la résolution de l’écran. Au dézoom, il conserve la couverture des traits fins jusqu’à l’échelle du pixel.

## Relier des tableaux

1. Choisissez **Lien** et cliquez à l’emplacement du bloc.
2. Choisissez **Nouveau sous-tableau** pour créer un enfant du tableau actuel, **Dans ce fichier** pour relier un tableau existant, ou **Autre fichier** pour ouvrir un sélecteur de fichier. La liste affiche le chemin de chaque tableau dans la hiérarchie. Vous pouvez la filtrer par nom.
3. Validez. Avec **Sélection**, double-cliquez sur le bloc pour rejoindre la destination. Avec **Lien**, cliquez sur le bloc pour modifier son libellé ou sa destination.

Utilisez **Retour** ou Alt + Flèche gauche pour revenir au tableau précédent, même après avoir changé de fichier. Le fil d’Ariane remonte aux tableaux parents. **Tableaux…** permet d’ouvrir directement n’importe quel tableau du fichier. Chaque tableau conserve sa vue et ses repères. Supprimer un bloc de lien laisse sa destination accessible depuis **Tableaux…**.

## Fichiers de tableau

**Fichier** permet de créer un tableau, d’ouvrir un fichier `.notesgraph`, d’enregistrer le tableau actif ou de l’enregistrer sous un autre nom. **Ctrl+S** lance aussitôt la sauvegarde en arrière-plan. Les changements sont aussi enregistrés automatiquement dans le fichier actif, qui contient tous ses tableaux et sous-tableaux.

La création, l’ouverture et l’enregistrement d’un tableau, les liens externes et l’export MP4 utilisent les dialogues du bureau. Sous Linux, ils passent par le portail XDG. Sous KDE Plasma, le dialogue retrouve les emplacements de Dolphin.

**Fichier** → **Ouvrir…** accepte aussi les PDF. Importez leurs pages en SVG dans le tableau actif, à la verticale, en grille, par sections d’après les signets du document ou en choisissant les pages de chaque ligne. Dans la disposition personnalisée, glissez les miniatures pour réordonner les pages et les déplacer d’une ligne à l’autre. La barre de progression affiche le nombre de pages rendues. Vous pouvez annuler pendant le rendu ou annuler l’import complet une fois qu’il est terminé. Les pages SVG et leurs images intégrées restent dans le fichier du tableau si le PDF original est déplacé ou supprimé.

L’import utilise les outils Poppler (`poppler-utils`). Sous Linux, après un premier lancement de NotesGraph, **Ouvrir avec → NotesGraph** ouvre le PDF dans un nouveau tableau sauvegardé sous `NotesGraph/Imports` dans le répertoire de données de votre compte. Vous pouvez également lancer `cargo run --locked -- document.pdf`.

Au démarrage, NotesGraph ouvre le fichier par défaut et retrouve le dernier tableau actif de ce fichier. Sous Linux, son chemin est `${XDG_DATA_HOME:-~/.local/share}/NotesGraph/Tableau.notesgraph`. Les autres tableaux restent accessibles depuis **Fichier** → **Ouvrir**.

La fenêtre s’affiche pendant la lecture du tableau. Les aperçus d’images et de PDF se chargent en arrière-plan. Pendant la session, NotesGraph garde les deux derniers fichiers quittés en mémoire et les relit si leur contenu sur disque a changé.

Un fichier `.notesgraph` est enregistré par défaut en JSON versionné sans compression. Pour activer gzip lors des prochaines sauvegardes, cochez **Édition → Paramètres… → Compresser les sauvegardes avec gzip**. NotesGraph ouvre les tableaux enregistrés dans les deux formats.

Les fichiers de la première version s’ouvrent comme des fichiers à tableau unique et adoptent le nouveau format à la prochaine sauvegarde. Un lien externe utilise le chemin du fichier cible. Si vous déplacez ce fichier, modifiez la destination du lien avec l’outil **Lien**.

### Cartes Minecraft

Dans **Fichier → Importer une carte Minecraft…**, choisissez une instance PrismLauncher équipée de JourneyMap. Les instances détectées sont proposées automatiquement. **Parcourir…** ouvre le sélecteur de dossiers du bureau. Vous pouvez aussi saisir le chemin d’une instance ou de son dossier `journeymap`.

Choisissez le monde et la vue à importer. La vue de jour, la vue topographique, la vue de nuit et les couches souterraines sont proposées lorsqu’elles sont présentes dans le cache. NotesGraph place les tuiles à leurs positions relatives, en laissant les zones inexplorées vides. Sur un tableau vide, un bloc Minecraft correspond à une unité du tableau et les axes X et Z deviennent les axes horizontal et vertical. Sur un tableau déjà rempli, la carte est placée à droite du contenu. Les tuiles sont intégrées à la sauvegarde et **Ctrl+Z** annule l’import en une fois.

Les nouvelles cartes affichent des pixels nets au zoom. Pour appliquer ce réglage à une carte déjà importée, faites un clic droit sur la carte et choisissez **Pixels nets**. Le niveau de détail du cache GTNH correspond à un pixel par bloc.

## Code source

Les fichiers `mod.rs` déclarent les modules et leurs réexports.

- `src/app/` contient l’interface, les raccourcis et les interactions.
- `src/board/` contient la caméra, les coordonnées et le rendu des objets.
- `src/document/` contient le format de fichier, la sauvegarde, l’historique des modifications et le format du presse-papiers.

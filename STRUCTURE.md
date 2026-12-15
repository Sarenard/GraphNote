# Structure de NotesGraph

Les fichiers `mod.rs` déclarent les modules et leurs réexports. `src/main.rs` lance eframe et choisit entre le chargement du tableau initial et l’import d’un PDF reçu en argument. `assets/` contient l’icône du stylo et sa licence.

## Interface et interactions

| Fichiers dans `src/app/` | Rôle |
| --- | --- |
| `background.rs` | Exécution des lectures et rendus d’import en arrière-plan, avec états Pending/Complete pour leurs résultats. |
| `application.rs` | État de l’application, fermeture, gestes, OCR et état explicite du dialogue actif; ordre de rendu des panneaux et dialogues. |
| `toolbar.rs`, `tool.rs`, `theme.rs` | Commandes, choix de l’outil, machines à états du cycle stylo-gomme sur Extra2, de la sélection transformable et du zoom à droite, choix de l’encre et du mode de texte sans boîte, palette de l’interface. |
| `size_control.rs` | Glissement proportionnel et saisie directe des tailles du stylo, de la gomme, du texte, des notes et des images. |
| `pen_presets.rs` | Choix et enregistrement des réglages de stylo dans la configuration utilisateur. |
| `frame_stats.rs` | Fréquence d’affichage et temps CPU par image dans la barre d’état. |
| `canvas.rs` | Surface de travail, transitions des gestes du pointeur, dessin du stylo et de la flèche, accrochage à la grille, déplacement et zoom de la vue. |
| `wayland_tablet.rs` | Réception des événements du stylet sous Wayland, états des boutons/contact et conversion en événements de pointeur egui. |
| `selection.rs`, `eraser.rs`, `bucket.rs` | Sélection, déplacements d’objets, gomme par objet ou par zone avec taille réglable, et remplissage des contours fermés. |
| `selection_menu.rs`, `selection_transform.rs` | Menu contextuel de sélection, groupement, ordre de superposition et poignées de rotation et de mise à l’échelle. |
| `resize.rs` | Poignées et gestes de redimensionnement des notes et des images sélectionnées. |
| `navigation.rs`, `waypoints.rs` | Navigation entre tableaux, liste et éditeur des repères. |
| `editor.rs`, `image_editor.rs`, `link_editor.rs` | Dialogues d’édition des notes, images et liens. |
| `inline_note.rs` | Saisie clavier, validation des formules et création de notes directement sur le tableau. |
| `settings.rs` | Préférences utilisateur, mode d’écriture par défaut et option de compression des sauvegardes. |
| `ocr.rs` | Machine à états de capture, attente et résultat de la reconnaissance par Tesseract. |
| `editing.rs`, `native_clipboard.rs` | Raccourcis d’édition, navigation entre révisions, état du collage en attente et échanges avec le presse-papiers système. |
| `history_panel.rs` | Liste latérale des révisions, défilement et retour à une révision. |
| `history_graph.rs` | Vue graphique de l’historique, disposition des branches, renommage des révisions et confirmation de la suppression de l’historique. |
| `timelapse.rs`, `timelapse_crop.rs`, `timelapse_render.rs`, `timelapse_video.rs` | États de rendu, d’attente, de recadrage et d’export du timelapse, capture OpenGL hors écran et encodage MP4 en arrière-plan. |
| `files.rs`, `file_picker.rs`, `desktop.rs` | Ouverture, sauvegarde et validation des destinations choisies, association du lanceur Linux. |
| `file_loading.rs` | États de chargement, d’attente de sauvegarde et de fin lors du démarrage ou d’un changement de fichier; l’application affiche le tableau avant la fin du chargement d’historique. |
| `native_file_picker.rs` | Dialogues d’ouverture, d’enregistrement et de choix de dossier du bureau, via le portail XDG sous Linux. |
| `pdf.rs`, `pdf_source.rs`, `pdf_layout.rs` | Dialogue d’import, lecture et rendu des pages avec Poppler, disposition des images sur le tableau. |
| `pdf_custom.rs` | Disposition personnalisée des PDF par glisser-déposer avec miniatures. |
| `journey_map.rs`, `journey_map_source.rs` | Import de cartes Minecraft, détection des instances PrismLauncher et placement des tuiles JourneyMap par monde et couche. |

## Coordonnées et rendu

| Fichiers dans `src/board/` | Rôle |
| --- | --- |
| `coordinates.rs`, `camera.rs` | Coordonnées du tableau à précision étendue, projection écran, zoom et maillage mis en cache de la grille de fond, adaptative ou verrouillée. |
| `capture.rs` | Signalement des images et tuiles en cours de préparation pendant une capture hors écran. |
| `formula.rs`, `vector.rs`, `vector_clip.rs` | Composition mathématique vectorielle avec RaTeX, alignement des formules dans le texte, contours et découpage aux zooms extrêmes. |
| `vector_tiles.rs` | Réutilisation des textures des notes pendant le zoom et états explicites de rendu détaillé de la zone visible. |
| `link.rs` | Bloc de lien et référence à un tableau local ou externe. |
| `items/item.rs`, `items/geometry.rs` | Types d’objets, appartenance à un groupe et géométries pour la sélection, la gomme et le seau. |
| `items/transform.rs` | Placement des objets tournés ou redimensionnés et projection de leur géométrie. |
| `items/cutout.rs` | Découpes persistantes, cache des masques par vue et aperçu incrémental de la gomme. |
| `items/fragment.rs` | Découpe polygonale à la fin du geste de gomme, contours indépendants et projection de leurs masques. |
| `items/drawing.rs`, `items/brush.rs`, `items/stroke_mesh.rs` | Données des traits, lissage anti-oscillation à l’écran, projection, caps et maillages. |
| `items/note.rs`, `items/image.rs`, `items/fill.rs` | Données et rendu des notes, images PNG et régions remplies. `image.rs` gère les états de décodage détaillé et le cache des textures chargées à la demande. |
| `items/svg_page.rs` | Pages PDF en SVG avec aperçu PNG préchargé et état des tuiles en attente, en rendu, prêtes ou en échec. |
| `items/image_pixels.rs` | Rendu des pixels visibles à précision étendue au zoom extrême. |
| `items/image_previews.rs` | Préchargement et décodage des images à différents niveaux de détail en arrière-plan. |

## Fichiers de tableau

| Fichiers dans `src/document/` | Rôle |
| --- | --- |
| `asset_store.rs` | Stockage latéral atomique et dédupliqué des PNG, avec références résolues à la demande à l’ouverture. |
| `model.rs`, `board.rs` | Format versionné avec lecture JSON directe, hiérarchie des tableaux, contenu et rendu du tableau actif avec regroupement des maillages de stylo. |
| `paint_cache.rs` | Réutilisation des maillages de stylo et des géométries d’interaction tant que la vue et le contenu du tableau ne changent pas. |
| `storage.rs` | Manifeste gzip compact, états explicites de sauvegarde et de chargement d’historique, PNG latéraux, migration automatique, écritures en arrière-plan et atomiques, cache et réouverture du dernier fichier actif. |
| `history.rs`, `clipboard.rs` | Arbre persistant des révisions réversibles, déplacements stockés comme translations compactes, noms personnalisés et format des objets copiés. |
| `timelapse.rs` | Lecture d’une branche de l’historique sur une copie du document et accès aux dates des révisions. |
| `visibility.rs` | Index spatial, filtrage selon le champ et le seuil d’un pixel, et réutilisation de l’ordre de rendu à vue fixe. |

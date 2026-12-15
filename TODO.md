# A faire

OPTIMISE OPTIMISE OPTIMISE. Laisse ce truc dans les TODO, mais ne le run qu'une fois par prompt au max, en optimisant tout ce que tu peux. (fais le EN DERNIER si y a plus rien dans le #a faire). Structures de données smart etc Hésite pas à te demander ce que ferait un expert en informatique si il devait optimiser ce qu'il se passe (structures de donénes utiles, optimisations pratiques...), demande moi au besoin, puis fait le.

# Fait

Ok je veux que le second bouton spécial de la souris soit un autre bind de ctrl+Z.

Rendre explicites les états et transitions de fermeture, sauvegarde, gestes, OCR, chargement, collage, timelapse et rendu des images.

Améliorer le système de sauvegarde : PNG latéraux et dédupliqués, historique gzip séparé et chargé après le tableau, compression gzip par défaut et déplacements de traits stockés comme translations compactes.

Lisser le rendu des traits de stylo sans introduire d’ondulations.

Régler la taille de la gomme avec Ctrl + molette, comme celle du stylo.

Sauvegarder les timestamp d'ajout des éléments (sans faire lagguer), pour permettre quand on sélectionne un bout (ou carrément le canvas?) d'exporter une vidéo timelapse de la création de cet élément. (ou alors fais une fenetre où tu peux choisir le timestamp de début et de fin (quand je clique qq part sur la barre totale d'edit (qui respecte l'ordre mais pas le temps réel, fais en sorte que ça soit linéaire en edits) en cliquant (et ça render la frame en question à l'écran dans l'autre fenetre) et ça fait une vidéo à partir de ça)). En fait c'est gros donc si tu fais ça fait pas le pass d'opti, et fait le dans une branche "timelapse".

fais en sorte que la page des reperes soit cachée par défaut.

Fais en sorte que le fichier qui s'ouvre quand j'ouvre l'appli soit le dernier qui était ouvert à la fermeture de l'appli.

Rajouter une option quand je clic droit sur une image : bring to the back / bring to the front.

Ajouter **void history** et **void parallel branches** à la vue de l’historique.

Sauvegarder l’arbre de l’historique des modifications avec le fichier du tableau.

Ajouter **Advanced → snap to dot grid** pour accrocher le stylo aux points de la grille.

Ajouter **Advanced → Lock dots** pour figer le niveau de la grille au zoom.

Réutiliser la liste ordonnée des objets visibles à vue fixe, même sur les tableaux sans traits de stylo.

Quand je scale une boite avec du texte (natif ou latex), faire en sorte que ça scale aussi automatiquement la taille du texte dedans.

Avoir la meme façon de scale une image que le texte actuellement.

Harmoniser la taille et la ligne de base du texte et des formules LaTeX dans une même phrase.

Écrire en LaTeX par défaut et pouvoir changer le mode d’écriture dans les paramètres.

Améliorer le rendu vectoriel des formules LaTeX, notamment les racines, et accepter les délimiteurs copiés depuis Overleaf.

Conserver les contours des pixels des cartes JourneyMap au zoom et permettre d’activer ce rendu sur les cartes déjà importées.

Importer les cartes Minecraft en vue de dessus à partir des tuiles JourneyMap de l’instance GTNH.

Afficher les branches de l’historique dans un arbre graphique disposé automatiquement et permettre de renommer ses révisions.

Ajouter un historique d’annulation et de rétablissement en arbre, parcourable depuis le menu Édition.

Réutiliser le maillage de la grille à vue fixe, filtrer plus vite les objets entièrement visibles et charger les tableaux sans construire d’arbre JSON intermédiaire.

Fais en sorte que si jamais j'utilise la gomme dans un objet et que je fais un trou (genre rends le truc non connexe), ça le transforme en 2 objets distincts (notemment au niveau de la sélection). Et que si j'efface complètement un truc ça disparaisse effectivement, aussi.

Rendre les scrolleurs divers (par exemple le changement de taille du texte) infinis dans les 2 sens, et proportionnels (un mm mouvement doit changer un % constant de la valeur, pas une valeur constante). Le texte est déjà fait.

Faire des presets de stylos qu'on puisse save. Et propose par défaut "surligneur" : R255G255B0A131 et stylo rouge : R255G0B0A255.

Fluidifier la gomme sur le tableau Test en réutilisant les masques et les tuiles, et en calculant l’aperçu au fil du geste.

Je veux que quand je sélectionne une zone de texte, pouvoir la resize directement. De plus, le texte centré et au milieu par défaut.

Est-ce possible de faire en sorte que dès que j'écris sur le clavier ça ouvre une zone de texte et ça écrit directement sans UI supplémentaire? vu que j'ai pas de commande de texte actuellement.

Optimiser le rendu sur les grands tableaux en réutilisant les maillages à vue fixe, en filtrant par sous-arbre et en conservant les mises en page pendant la transformation.

Grouper les maillages des traits de stylo au rendu, hors des gestes de sélection.

Rajoute une façon de pouvoir "tourner" une sélection/image etc. Dans le sens ou y a une ptite option qui ressemble à celle dans gimp ou quoi ou on peut faire tourner l'image/la selec. Pareil pour scale up/down

Ajouter les commandes clic droit « Grouper » et « Dégrouper » pour les objets sélectionnés.

Si on sélectionne juste un bout de qq chose, il faut pas que ça soit sélectionné (du coup quand on sélectionne du texte par dessus une image ça sélectionne pas l'image), il faut que tout l'objet soit dans la sélection pour que ça le sélectionne.

Rajoute le nombre de FPS et le temps que prends une frame à render.

Quand on importe un PDF, le texte (pas les images) je veux qu'il soit rendu en svg pour pouvoir bien zoomer dedans à l'infini. La page entière est conservée en SVG, avec ses images intégrées.

Quand je choisis "option custom" pour la répartition des pages d'un PDF, fais en sorte que je puisse faire ça graphiquement avec une preview et tout.

La sélection semble mal marcher quand y a des objets si petit qu'ils sont pas rendus dans la zone : utilise une strucre genre quad tree ou jsp pour mieux keep track de quoi est où.

Quand on importe un PDF, rajoute une barre de chargement.

Fais en sorte que quand je clique sur "ouvrir" ça ouvre le truc par défaut qui permet d'explorer des fichiers (ici dolphin)

Rajoute une feature qui prends un PDF, et le met dans l'appli. fais en sorte que le "open with" puisse prendre un pdf, et offre plusieurs options. La première devrait être de faire juste verticalement : les pages les unes sous les autres. La deuxième devrait faire une grille, la 3eme devrait essayer de respecter le sommaire, la 4eme offrirait une façon de customiser (des lignes, et chaque ligne on indique ce qu'on met, avec une interface pour que ça soit facile à faire). (load les pages en tant qu'image peut être? sauf si tu trouves mieux comme façon de faire.)

Rajoute un truc "surligneur" (ou alors un alpha channel sur la select de couleur?)

Le zoom a droite, en plus du + / - en haut de la barre à droite, fais en sorte que si je clique+glisse vers le haut/bas a droite de l'écran ça zoome/dezoome

La barre des points notables, fais en sorte que je puisse la collapse/decollapse

le seau est buggé autour des trucs de stylos, il épouse pas parfaitement, fixe ça.

Sur le bouton "Encre", rajoute la couleur blanche par défaut.

Dans agents.md rajoute l'info d'un structure.md, et dans structure.md explique la structure des fichiers (a jour), pour être moins gourmand en tokens.

Quand je clique alors qu'un menu est ouvert, si jamais c'est qu'un clic et pas un clic maintenu, ne pas faire un point

Fais en sorte que y ait pas de limite de taille sur les boites textes (pour l'instant le max est genre 96)

Fais un mode "seau de peinture" qui peint une zone en la remplissant, et une gomme

Le rendu du texte/latex fais en sorte qu'il soit pas pixelisé, mais qu'on puisse zoomer comme on veut (en brush quoi)

fais en sorte qu'une zone de texte/latex on puisse choisir la couleur du texte ET du fond, et qu'on puisse choisir RGBalpha

Le zoom lague alors que ya peu d'items, optimise de fou stp.

Je veux utiliser l'appli avec une tablette graphique, donc je veux une façon de gérer le zoom (zoom + ou -) à droite dans l'appli direct au lieu de souris.

Fais en sorte que quand je shift+glisse et que l'angle est quasi un multiple de 90°, ça snap

quand je dezoome le texte deviens illisible car des pixels se cachent avant que ça soit relevant de les cacher.

Change ton style de code : je veux que les fichiers mod.rs ne contiennent pas de code juste les imports nessessaires, donc met le code dans des fichiers séparés à chaque fois.

Quand on zoome bcp maintenant ça conserve en effet les brush, mais pas tous : parfois certains trucs depop, et donc on passe d'une ligne à un disque. fix ça.
Le zoom extrème autour de certains dessins bug encore : parfois ça fait agrandir le brush. fixe ça.

appuyer sur ctrl a fait crash
thread 'main' (709340) panicked at /home/sarah/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/epaint-0.33.3/src/mutex.rs:81:17:
DEBUG PANIC: Failed to acquire RwLock read after 10s. Deadlock?
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

Est ce que ça lag si jamais y a BEAUCOUP TROP d'objets? Si oui regarde comment optimiser pour ne pas afficher les objets qu'on ne devrait pas voir (off screen, ou plus petits qu'un pixel (vérifie la taille d'un pixel))

Les boites de sélection sont un peu janky quand on zoome dessus alors qu'elles sont touuutes petites.

Si jamais j'ai un brush de stylo TRES grand et que je zoome très très fort à coté parfois il disparait alors qu'on devrait encore le voir un peu. Fais en sorte que le zooming in soit parfait

Fais une meilleure arborescence de fichiers découpés en bouts et pas juste une montagne de .rs

Permettre un système de Zoom réellement INFINI.

Le bouton fond-grille, mets le sur la barre en bas à coté des trucs de zoom, à leur gauche.

Rajoute un mode qui permet de sélectionner un texte, l'OCR puis le transformer en zone de texte

j'ai ces erreurs :
(notesgraph:663015): Gtk-WARNING **: 08:02:57.756: Could not init tracker3 search engine: The name is not activatable

(notesgraph:663015): Gtk-WARNING **: 08:02:58.062: Could not init tracker3 search engine: The name is not activatable

(notesgraph:663015): Gtk-WARNING **: 08:02:58.248: Could not init tracker3 search engine: The name is not activatable

(notesgraph:663015): Gtk-WARNING **: 08:02:58.626: Could not init tracker3 search engine: The name is not activatable

(notesgraph:663015): Gtk-WARNING **: 08:02:59.254: Could not init tracker3 search engine: The name is not activatable
Jsp si c'est grave, mais essaye de comprendre pk et de faire en sorte soit qu'elles arrivent plus soit que bref démerde toi.

Adapter la taille du stylo automatiquement avec le niveau de Zoom (ET avoir une façon de le choisir soi même, ctrl+clic molette?)

Rajoute une façon de prendre des notes en couleur différentes (avec un sélectionneur de couleurs en haut, des couleurs de base et une façon d'en choisir de façon custom).

Pouvoir faire en sorte que le mode latex supporte du texte avec des formules dedans genre "Coucou $1+1=2$".

Rajouter de quoi modifier des cellules de texte : taille, centré/gauche/droite haut/bas/centré, couleur

Faire en sorte qu'une boite de texte soit responsive en taille en fonction du texte dedans, en hauteur comme en largeur.


Changer le logo de l'app pour qq chose de sobre PAS GENERE PAR IA du genre un stylo sombre et joli.

Rajoute un truc pour couper (ctrl+X)
fais en sorte que la copie le pasting et le ctrl X mettent vraiment des trucs dans le presse papier (?) La vraie idée derrière est plutôt de pouvoir permettre de copier/coller entre les fichiers et instances de l'app pas forcément de vraiment avoir des trucs dans le presse papier btw

A la souris, shift maintenu+souris fait une ligne droite entre le premier et le dernier click

Permettre de changer le fond (pour du full blanc/noir pour pouvoir dessiner).

Fais en sorte d'avoir un bouton (Entrée?) qui recenter.

Rajoute un ctrl+Z et un ctrl+Y (undo et redo)

Pouvoir écrire en language naturel, en latex.
Pouvoir faire des flèches etc
Pouvoir sélectionner des zones et les bouger
Faire des sortes de waypoint que l'on pourra mettre par terme clé, chapitre, partie...
Pouvoir dessiner au stylo libre.

Fais un système pour sauvegarder / ouvrir des canvas, avec un format de sauvegarde custom (et intelligent, genre si je dessine en (0, 0) et en (10000, 10000), tu stockes pas un truc 10k/10k stp)

Rajouter un nouveau type de block (en plus de texte, flèche etc : lien, où je peux faire un lien vers un autre canvas, et ou on peut aller dans un canvas dans un canvas etc. Un lien peut faire reference à n'importe quel canvas à n'importe quel niveau de hauteur dans un fichier, ou même a un canvas dans un autre fichier !! je veux que ça soit pratique à utiliser)

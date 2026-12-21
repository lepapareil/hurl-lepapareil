# Hurl UI

Client de bureau pour [Hurl](https://hurl.dev), écrit en Rust avec
[GPUI](https://www.gpui.rs/) et [GPUI Kit](https://gpui-kit.com/).
On ouvre un dossier de fichiers `.hurl`, sans conversion ni fichier de projet.
L'interface édite les requêtes et affiche les rapports ; les exécutables `hurl` et
`hurlfmt` restent les références pour l'exécution, la syntaxe et l'import cURL.

## Compiler et lancer

Les deux produits ont chacun leur workspace Cargo, leur `Cargo.lock`, leur
répertoire `target` et leurs paquets. Depuis la racine du dépôt :

### Interface seule

```sh
# Sur Ubuntu :
bin/install_prerequisites_hurlui_ubuntu.sh

rustup toolchain install 1.100.0 --profile minimal --component rustfmt,clippy
cargo +1.100.0 build --release --locked --manifest-path packages/hurlui/Cargo.toml
packages/hurlui/target/release/hurlui
```

Le [workspace de l'interface](Cargo.toml) contient `hurlui` et `hurlui_core`.
Il ne compile ni n'embarque les exécutables CLI. Sans eux on peut ouvrir et
éditer des fichiers, mais il faut `hurl` pour exécuter les requêtes et
`hurlfmt` pour les diagnostics de syntaxe, le formatage et l'import cURL.

Pour créer les distributions de l'interface dans `packages/hurlui/target/upload/`,
lancer `bin/release/create_hurlui_packages.sh` sous macOS (archive) ou Ubuntu
(archive et paquet Debian), ou `bin/release/create_windows64_hurlui_packages.ps1`
sous Windows (ZIP et installateur). Le paquet Debian recommande `hurl` sans
l'imposer, notamment pour les installations manuelles de la CLI.

- **Linux** : session Wayland ou X11, polices système, pilote Vulkan ou OpenGL
  compatible et portail de bureau pour les sélecteurs de fichiers. Sous X11,
  un thème de curseurs est nécessaire pour afficher la double flèche de
  redimensionnement (`adwaita-icon-theme-full` sur Ubuntu 22.04). Pour diagnostiquer
  le choix du pilote, lancer avec `RUST_LOG=gpui_renderer_wgpu=info`. Sous Xvfb,
  si le rendu Vulkan logiciel reste noir, un essai avec Mesa OpenGL est possible :
  `env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET LIBGL_ALWAYS_SOFTWARE=1 VK_ICD_FILENAMES=/dev/null xvfb-run -a packages/hurlui/target/release/hurlui`.
- **Windows et macOS** : utiliser les outils MSVC ou Xcode.
  Les scripts de packaging ciblent ces plateformes ; la validation graphique
  de cette migration a été réalisée sur Linux x86-64 uniquement.

### CLI séparée

Installer le paquet `hurl` ou, avec les prérequis de la CLI, le compiler :

```sh
cargo build --release --locked --workspace
export PATH="$PWD/target/release:$PATH"
packages/hurlui/target/release/hurlui
```

Le [workspace racine](../../Cargo.toml) ne construit que `hurl`, `hurlfmt`
et `hurl_core`, même avec `bin/release/release.sh --workspace` ou son équivalent
PowerShell. Cette séparation empêche la fonctionnalité `serde_json/preserve_order`
de GPUI de modifier l'ordre des résultats JSONPath de Hurl.

Utiliser de préférence `hurl` et `hurlfmt` de la même version que Hurl UI.
L'application les cherche à côté de son exécutable, dans le `PATH`, puis dans
les répertoires d'installation usuels. **Preferences** permet d'indiquer le
chemin de `hurl` ; son voisin `hurlfmt` est alors recherché en priorité.

Les commandes de fenêtre partagent la barre du logo **Hurl UI** lorsque le
bureau le permet. Sous Linux, la barre intégrée propose les trois boutons
**Minimize**, **Maximize** ou **Restore**, et **Close**, même si le thème
du bureau masque certains boutons. Faire glisser l'espace libre pour déplacer
la fenêtre, ou double-cliquer pour l'agrandir ou la restaurer selon les
réglages du système. Si le bureau impose sa propre barre de titre, les
commandes ne sont pas dupliquées. Sous WSLg, privilégier Wayland avec Vulkan :
le serveur X11 de WSLg peut imposer sa propre barre.

Au survol, les flèches du logo **Hurl UI** font un demi-tour dans le sens
horaire, puis reviennent en sens inverse au départ de la souris.
Cliquer sur le logo en haut à gauche pour afficher les sorties
complètes de `hurl --version` et `hurlfmt --version` dans une fenêtre modale.
`hurlui --version` affiche la version sans ouvrir de fenêtre ni accéder au
profil. Les jobs de packaging vérifient ainsi le chargement du client livré
dans les archives Linux et macOS, les paquets Debian, le ZIP et l'installation
Windows. Ce contrôle ne teste pas le pilote graphique.

## Utilisation

1. Dans la barre du haut, survoler les icônes pour afficher leurs noms.
   **Open folder** ouvre un ou plusieurs dossiers. **Create folder** (dossier avec
   un `+`) crée un dossier dans le répertoire parent choisi. Si une racine ouverte
   contient déjà le dossier ajouté, Hurl UI déplie la branche correspondante au lieu
   d'ajouter une seconde racine. Par exemple, si `/tmp` est ouvert, `/tmp/test`
   apparaît sous `/tmp`. Le panneau défile jusqu'au dossier ouvert ou créé et le
   sélectionne sans ouvrir d'onglet. **Open folder** ne montre que les branches
   contenant au moins un fichier `.hurl`, même dans un sous-dossier. La racine
   choisie et les dossiers ajoutés explicitement restent visibles même vides.
   À chaque niveau, les fichiers apparaissent avant les sous-dossiers.
   **Search Hurls folders** (dossier avec une loupe) ouvre une boîte de dialogue
   sans changer d'onglet. Choisir une racine puis cocher les dossiers contenant des
   fichiers `.hurl`. **Import** les ouvre avec leurs sous-dossiers sans copier les
   fichiers. Les dossiers déjà couverts par une racine ouverte sont cochés et désactivés.
   Le filtre porte sur les chemins,
   les noms, les méthodes et les URL. Par défaut, le filtre recherche du texte
   littéral. Activer **`.*`** pour utiliser une expression régulière, par
   exemple `^(users|orders)$` pour sélectionner deux dossiers et leur contenu.
   Les deux modes ignorent la casse. Une expression invalide est signalée
   sous le champ et bloque l'exécution des dossiers.
   Le bouton **~~abc~~**, à droite de **`.*`**, isole les fichiers et dossiers manquants de
   l'historique, en gardant leurs dossiers parents pour les situer.
   Il se combine au texte ou à la regex. Dans ce mode, le runner de dossier
   n'a aucun fichier à exécuter.
   Les fichiers absents connus par le dernier lancement d'un dossier restent
   recherchables par nom ou chemin, même après avoir effacé puis réappliqué
   le filtre. Ils ne sont jamais inclus dans un nouveau lancement.
   `Ctrl+P` place le curseur dans le filtre ;
   `Entrée` ouvre la première requête visible ou, à défaut, le premier fichier.
   **Refresh** relit l'arborescence.
2. Dans **Folders**, survoler une ligne pour remplacer l'icône du dossier, du
   fichier ou le badge HTTP de la requête par **Run**. Les autres actions apparaissent à droite sans décaler
   le début du nom. Survoler un nom pour lire le chemin complet.
   Sans fichier `.hurl`, le fond jaune de l'icône du dossier s'estompe et
   réapparaît doucement. Une infobulle remplace **Run** et indique comment
   l'activer : ajouter un fichier `.hurl` dans le dossier ou un de ses sous-dossiers.
   **New file** et **New subfolder** créent un élément dans le dossier de la ligne.
   **Rename** et **Reveal in file manager** sont disponibles pour les dossiers
   et les fichiers. Seuls les dossiers proposent **Options** dans l'arborescence.
   Pour une requête, modifier la section `[Options]` du texte Hurl ou l'onglet
   **Options** du formulaire : ces deux vues écrivent dans le fichier `.hurl`.
   Sur une racine, **Close folder** retire le
   dossier de la liste après confirmation, sans l'effacer du disque.
   **Delete** ouvre une boîte de dialogue qui précise la cible : requête,
   fichier et ses options, ou sous-dossier et tout son contenu. **Cancel**
   ou `Échap` annule la suppression.
   Pour créer un fichier ou un dossier, saisir le nom dans la boîte de dialogue,
   puis valider avec **Create** ou `Entrée`. `Échap` annule la création.
   Pour un fichier, choisir aussi la méthode HTTP (`GET` par défaut). L'extension
   `.hurl` est ajoutée si nécessaire. Le fichier est créé vide et le formulaire
   de la première requête s'ouvre directement : saisir l'URL suffit.
   Les actions sur les fichiers et dossiers conservent le filtre et ses modes.
   Si le nouveau fichier ne correspond pas au filtre, il reste masqué dans
   l'arborescence jusqu'à ce que vous modifiiez ou effaciez le filtre.
   Pour ajouter une requête à un fichier existant, cliquer sur
   **New request** (`+`) à droite de son nom.

   Par défaut, seuls les dossiers et fichiers sont visibles. Dans **View**
   (icône œil), cocher **Show requests** pour afficher les requêtes sous les
   fichiers. Décocher **Show files** masque les fichiers et leurs requêtes.
   Les deux choix sont conservés au redémarrage. Lorsque les fichiers sont
   visibles, le filtre les retrouve aussi par leurs requêtes masquées.

   Cliquer sur le nom d'un dossier ouvre son **Folder run** sans lancer
   d'exécution. Cliquer sur un fichier ouvre l'éditeur. Le chevron déplie
   ou replie la ligne sans ouvrir d'onglet. Avec **Show requests**, un tiret
   remplace le chevron des fichiers sans requête. Les onglets reprennent les icônes
   de l'arborescence : dossier pour le runner, fichier pour l'éditeur brut,
   méthode HTTP pour une requête. Chaque méthode proposée a sa propre couleur,
   reprise par le point du formulaire et les badges de l'arborescence, des onglets
   et du runner. Le rouge et le vert restent réservés aux résultats.
   Un trait fin sépare les racines
   ouvertes, même lorsqu'elles portent le même nom. Pour parcourir une longue liste,
   faire glisser la barre de défilement à droite de l'arborescence.
   Pendant une recherche, les résultats
   sont dépliés sans modifier l'état enregistré de l'arborescence.
   Cliquer sur une entrée pour ouvrir son formulaire. Le champ de méthode
   propose une liste et accepte aussi la saisie libre. Les actions **Import cURL**,
   **Duplicate request**, **Reveal in file manager** et **Delete**
   sont accessibles au survol, sans ouvrir la requête au préalable.
   Dans **Import cURL**, coller la commande dans la boîte de dialogue, puis
   cliquer sur **Import**. Les lignes continuées par `\` sont acceptées.
   En cas d'erreur, corriger la commande sur place ou annuler avec `Échap`.
3. **Send** enregistre les modifications puis exécute une entrée
   (`--from-entry N --to-entry N`). Avec **Chain**, les entrées précédentes
   sont aussi exécutées, pour réutiliser leurs captures. **Run request** dans
   l'arborescence ouvre ou réactive la requête et lance **Send**. **Run** exécute le
   fichier. Dans l'arborescence, **Run file** ouvre ou réactive l'onglet du
   fichier et exécute toutes ses requêtes, sans déplier ni replier la ligne.
   Un clic court sur **Run folder** lance à la suite les fichiers `.hurl`
   du dossier et de ses sous-dossiers, même si un fichier échoue. Comme dans
   **Folders**, le runner traite les fichiers de chaque dossier avant de
   descendre dans ses sous-dossiers. Le filtre
   limite les deux modes d'exécution aux fichiers correspondants. Si une
   requête correspond, son fichier entier est joué pour préserver les captures.
   Replier un dossier ou masquer les fichiers dans **View** ne change pas
   la sélection. Sans filtre, tous les fichiers sont exécutés.
   Maintenir le bouton pendant
   500 ms affiche deux icônes au-dessus : **Run sequentially** (liste
   numérotée) et **Run in parallel** (flèches divergentes). Glisser vers
   une icône puis relâcher, ou relâcher et cliquer sur le mode voulu.
   `Échap` ou un clic extérieur ferme le menu sans lancer d'exécution.
   Dans le runner, le sélecteur à côté de **Run** indique en rose le mode
   choisi dans l'arborescence (séquentiel par défaut). Chaque onglet garde
   son propre choix. Changer de mode ne lance rien et conserve les résultats
   affichés. Cliquer sur **Run** ou utiliser `Ctrl+Entrée` pour exécuter le
   dossier dans le mode sélectionné avec le filtre en cours.
   Le mode parallèle utilise `--jobs` du dossier, hérité des dossiers parents
   et des préférences, sinon le nombre de processeurs disponibles. Les requêtes
   d'un même fichier restent ordonnées. Les résultats conservent l'ordre
   des fichiers, même si leurs réponses arrivent dans le désordre.
   Plusieurs onglets peuvent s'exécuter en parallèle. Le bouton animé indique
   une exécution en cours. Dans l'onglet, une horloge bleue remplace l'icône
   en fondu et s'efface après au moins 500 ms, sans retarder la réponse.
   Les badges et le bandeau de réponse affichent le résultat en blanc
   sur fond vert bouteille (**Passed**) ou bordeaux (**Failed**). Dans le runner,
   un trait de la même couleur précède chaque badge **Passed** ou **Failed**.
   **Stop**, à côté de
   **Run** ou **Send**, annule tous les fichiers en cours et en attente
   de l'onglet actif uniquement. Pour modifier le fichier sur disque,
   attendre la fin des exécutions qui le lisent. Quitter avec confirmation
   arrête toutes les exécutions.
4. Le panneau de résultat distingue **Request** et **Response**. **Request → Raw**
   affiche la méthode, l'URL résolue, les en-têtes réellement envoyés, les
   paramètres et les cookies de l'échange sélectionné. La commande cURL du
   rapport Hurl donne les données d'envoi de l'entrée initiale, pas une
   retranscription du corps de chaque redirection. **Request → Variables** liste
   les fichiers chargés dans l'ordre et leur portée au lancement. Cliquer sur
   un fichier enregistré pour ouvrir son éditeur. En dessous figurent les
   variables référencées dans la
   requête, avec leur valeur avant application des filtres. Les captures des
   entrées précédentes sont prises en compte. Les secrets sont masqués par
   `***` avant sauvegarde du résultat. Une valeur que Hurl UI ne peut pas
   déterminer est indiquée comme indisponible. Modifier un fichier ou la
   sélection après l'envoi ne change pas le résultat enregistré.
5. En cas de réussite, **Response → Pretty body** affiche la réponse HTTP.
   Hors du runner, en cas d'échec, **Console** s'ouvre à la fin
   de la sortie colorisée de Hurl. Après annulation, **Tests** présente le
   diagnostic. Les sous-onglets de **Response**, dans l'ordre, sont :
   **Raw** (version HTTP, statut, en-têtes dont chaque `Set-Cookie`, ligne
   vide puis corps), **Pretty body**, **Raw body** (texte seul sans mise en
   forme), **Headers** (en-têtes reçus uniquement), **Tests**, **Timeline**
   et **Console**.

   Dans **Tests**, survoler un résultat puis cliquer sur la flèche sur fond
   rose qui remplace le numéro de ligne pour retrouver le champ correspondant.
   Dans un onglet fichier, le contour rose relie le test à la ligne de
   l'assertion dans l'éditeur brut, sans ouvrir d'onglet. La sous-vue
   de requête, si elle est ouverte,
   affiche la requête correspondante. Dans un onglet requête, le contour
   rejoint directement le champ du formulaire.

   **Pretty body** affiche les images, un arbre JSON dépliable (**Tree**) ou
   le JSON indenté (**Formatted**). L'aperçu HTML natif rend notamment les
   titres, paragraphes, listes et tableaux, sans exécuter de JavaScript,
   ouvrir les liens ni charger les images intégrées au document. Consulter
   l'aperçu ne déclenche donc aucune requête réseau supplémentaire. Il ne
   reproduit pas la mise en page CSS d'un navigateur. Les documents HTML de
   plus de 2 Mio ou de plus de 64 niveaux restent en mode texte, tout comme
   les corps tronqués. Les vues brutes utilisent le corps chargé par Hurl UI
   (décompressé si possible) et signalent les corps binaires ou omis. Le statut HTTP
   apparaît sur la ligne de l'appel, devant la méthode et l'URL. Comme la taille
   du corps, il concerne l'échange sélectionné ; **Passed** ou
   **Failed** et la durée concernent l'exécution du fichier. **Call** change
   d'échange HTTP ; **Previous** et **Next** changent de fichier. Dans une réponse
   JSON ou XML, un clic droit permet de copier le JSONPath ou XPath, seul ou sous
   forme de requête Hurl.

Les vues utilisent le rapport masqué de Hurl. Ses fichiers de corps ne sont
pas masqués par la CLI : Hurl UI remplace les secrets connus par `***` avant
l'affichage. Quand seul Hurl connaît les valeurs à masquer (capture `redact`,
`--secrets-file` ou secret du fichier de configuration Hurl), les corps de
l'exécution sont masqués en entier. Pour les captures `redact`, Hurl UI
n'ajoute pas la verbosité des préférences, incompatible avec ces captures.

**Timeline** place tous les appels du fichier sur une échelle commune en conservant
les intervalles entre appels. Chaque groupe indique le décalage de départ, le total
et une ligne par phase : DNS, TCP, TLS, préparation, attente du premier octet et
transfert. Les durées inférieures à une milliseconde sont affichées en microsecondes.
Survoler le nom d'une phase pour lire son explication, ou sa barre pour
afficher la durée mesurée. Les phases se suivent sans chevauchement. Les
barres très courtes occupent au moins 16 pixels pour faciliter le survol :
la largeur des autres phases est ajustée, sans modifier les durées indiquées.
Une phase sans mesure est notée **N/A**, sans barre inventée. Cliquer sur un groupe
puis sur **Details** pour consulter la commande cURL et les mesures brutes de Hurl,
ou ouvrir **Request**, **Pretty body** ou **Headers** pour cet échange.

Faire glisser les séparateurs pour redimensionner la barre latérale et les
panneaux de requête et de réponse. Un double-clic sur un séparateur ajuste le
panneau de gauche (ou celui du haut en vue empilée) à son contenu, en gardant
de la place pour l'autre panneau. Dans l'explorateur, le calcul prend en compte
les lignes de l'arborescence dépliée et filtrée, même hors écran.
La largeur de la barre latérale est mémorisée.
Survoler les icônes pour lire leur rôle.

### Enregistrement automatique et annulation

Hurl UI enregistre les modifications après **300 ms sans frappe** dans le texte
brut, les formulaires, les options, les fichiers de variables et les préférences.
Changer d'onglet, lancer une exécution, fermer un onglet ou quitter l'application
déclenche l'enregistrement sans attendre. Pendant l'exécution d'un fichier,
ses modifications sont différées jusqu'à la fin de l'exécution.

Les flèches **Undo** et **Redo** annulent et rétablissent la saisie frappe
par frappe, y compris les retours à la ligne, sans attendre l'enregistrement.
Un collage reste une seule opération. Le texte brut, la sous-vue et les onglets
de requête d'un même fichier partagent un historique. Les autres fichiers, les options,
chaque fichier de variables et les préférences ont des historiques distincts.
Fermer puis rouvrir un onglet conserve cet historique. Il reste en mémoire
et disparaît à la fermeture de l'application.

Un point rouge indique qu'une modification n'a pas pu être enregistrée.
Si un formulaire est incomplet, la dernière version valide reste sur disque.
Corriger la saisie ou l'annuler. Le texte brut, lui, est enregistré même
si sa syntaxe est incorrecte. Si le fichier a changé sur disque, copier
les modifications locales avant de fermer et rouvrir l'onglet.

### Onglets et déplacements

Chaque nouvel onglet s'ouvre tout à gauche. Sélectionner un onglet déjà ouvert
ne modifie pas sa position. Si les onglets débordent, les chevrons fixes à
droite activent l'onglet voisin et le rendent visible. La molette fait défiler
la barre sans changer la vue active.

Le trait rose en haut de la vue suit le contour de l'onglet actif. Dans
**Folders**, la ligne sélectionnée est encadrée de gris et ouverte à droite
sur la vue.

Pour réordonner les onglets, maintenir le bouton gauche sur un titre et le
glisser vers un autre onglet. Entrer sur un voisin suffit pour intervertir les
deux onglets. Plus loin, viser la moitié gauche ou droite pour insérer l'onglet
avant ou après la cible. Le trait rose reste centré sur la séparation, quel que
soit le côté survolé, et ne montre que les positions qui changent l'ordre.
L'onglet actif reste le même et le nouvel
ordre est conservé au redémarrage.

Un clic du milieu ferme l'onglet visé, même inactif. Comme la croix en haut à
droite de l'onglet actif et
`Ctrl+W`, il demande confirmation uniquement si l'enregistrement échoue et
refuse de fermer un onglet dont l'exécution n'est pas terminée.

Au démarrage, Hurl UI restaure le filtre de **Folders** et son mode **`.*`**,
puis défile jusqu'à la dernière ligne sélectionnée si elle est encore visible.
Les fichiers, requêtes enregistrées, runners et outils (**Preferences**, **Options**,
**Variable files** et **Search**) retrouvent leur ordre et l'onglet actif.
Une requête est repérée par son numéro dans le fichier actuel : si les entrées
ont été réordonnées entre deux sessions, vérifier la requête avant l'envoi.
Lorsqu'un fichier ou dossier est supprimé en dehors de Hurl UI, il reste
visible, même s'il n'avait pas d'onglet ouvert. Les fichiers et dossiers
mémorisés qui ne sont plus à leur emplacement
apparaissent barrés à leur place dans l'arborescence, dans l'ordre habituel.
Une pastille jaune pulse à gauche de leur icône. Survoler la pastille ou
le nom barré affiche le chemin attendu. La croix qui apparaît au survol du
nom permet de retirer la référence sans rien supprimer sur le disque.
Le même principe s'applique aux fichiers de variables : tant qu'ils manquent,
ils ne sont pas utilisés. Les requêtes dont le numéro n'existe plus ne sont
pas rouvertes. Les saisies non appliquées et les résultats de recherche ne
sont pas restaurés.

Chaque onglet fichier, requête ou runner encore ouvert retrouve sa **dernière
exécution complète**, réussie ou non, sans renvoyer de requête. Un arrêt ou
une exécution partielle ne remplace pas ce résultat. Fermer l'onglet ou
effacer ses résultats supprime son résultat enregistré.

La gomme **Clear results**, à droite de **Run** ou **Send**, vide la réponse
et retire la pastille de résultat sans modifier le fichier ni la requête.
Elle est désactivée pendant l'exécution ou s'il n'y a rien à effacer.
Le runner retrouve les fichiers du filtre actuel à l'état **Ready** et
conserve son mode d'exécution.

Les rapports et réponses sont enregistrés après masquage dans `runs/`, séparément
de `state.json`, dans le répertoire de configuration. Ces données ne sont pas
chiffrées : les réponses peuvent encore contenir des informations privées qui
ne sont pas déclarées comme secrets.

**Rename** et **Duplicate** ouvrent une boîte de dialogue pour saisir le nouveau
nom. **Rename** modifie le nom sur disque, y compris celui d'un dossier racine.
Les onglets ouverts, les options et les fichiers de variables suivent le nouveau chemin.
Fermer d'abord les sous-dossiers ouverts séparément comme racines.

Dans **Folders**, faire glisser un fichier ou un sous-dossier sur un
dossier de la **même arborescence**, y compris sa racine. Vérifier la destination
puis choisir **Move** ou **Cancel**. Le fichier `.hurl.options` accompagne son
fichier `.hurl` ; un dossier est déplacé avec tout son contenu. Les onglets
ouverts suivent le nouveau chemin. Les conflits de noms bloquent l'opération.
Corriger les éventuelles erreurs d'enregistrement et arrêter les exécutions au préalable.
Les chemins relatifs à l'intérieur des requêtes ne sont pas réécrits et les
options héritées peuvent changer dans le nouveau dossier.

### Résultats d'un dossier

**Folder run** affiche les fichiers sélectionnés par le filtre à l'état
**Ready**, avec leurs méthodes HTTP sous chaque nom de fichier, même si
**Show requests** est désactivé. Au survol, utiliser **Open file in tab** ou
**Open request in tab** à droite du nom pour ouvrir le fichier ou la requête
dans un onglet dédié ou réactiver son onglet existant, sans lancer d'exécution
ni changer la sélection du runner. Cliquer sur **Run** pour démarrer.
Modifier le filtre ne change ni l'exécution en cours ni ses résultats :
le nouveau filtre s'applique au prochain lancement.
La vue affiche la progression, les réussites, les échecs et la durée écoulée.
Un fichier terminé avec succès sans aucune requête exécutée reçoit le badge
gris **(no entry)**. Son compteur est distinct de **passed** et **failed**.
Le panneau **Response** conserve le résultat fourni par Hurl.

La gomme d'une ligne efface uniquement les résultats de ce fichier. Il revient
à l'état **Ready** avec ses requêtes. Si sa réponse était affichée, **Response**
se vide ; sinon, la réponse sélectionnée reste visible.

Si un fichier du dernier lancement a disparu, son nom est barré dans
**Folder run**. Ses requêtes et réponses restent consultables, même si le
dossier entier a disparu. La gomme sur sa ligne retire uniquement ce fichier
du rapport enregistré et vide **Response** si sa réponse était affichée.
La croix dans **Folders** et la gomme du runner sont indépendantes.

Chaque lancement ouvre **Response → Pretty body**. Le sous-onglet choisi
ensuite reste sélectionné en passant d'une méthode ou d'un fichier à l'autre,
même en cas d'échec. Par exemple, ouvrir **Timeline** puis cliquer sur plusieurs
méthodes pour comparer leurs durées. En cas de redirection, chaque échange a sa
propre ligne. **Console** conserve la trace du fichier entier. Cliquer sur
le nom du fichier pour retrouver l'ensemble de ses tests et de ses échanges.
Dans **Tests**, la flèche ouvre ou réactive le fichier sur la ligne de
l'assertion. Le contour rose la relie au champ de la sous-vue requête.
Les résultats restent dans le runner.
La sélection reste stable pendant que les fichiers suivants s'exécutent.
**Stop** interrompt le fichier en cours et marque les fichiers restants
**Skipped**. Les résultats restent disponibles jusqu'à la prochaine exécution
du dossier, à leur effacement ou à la fermeture de l'onglet.

### Recherche dans les dossiers

Pour trouver de nouvelles collections, utiliser **Search Hurls folders**.
Pour chercher du texte, `Ctrl+Maj+F` (**Search file contents** dans la palette)
ouvre l'onglet **Search** qui cherche
dans le contenu enregistré des fichiers `.hurl` des dossiers ouverts,
y compris les dossiers repliés. Saisir du texte puis valider avec `Entrée`.
La recherche est littérale, sans distinction de casse, et affiche les
500 premières lignes correspondantes. Cliquer sur un résultat pour ouvrir
et sélectionner la ligne. Les saisies non appliquées, fichiers de variables et
secrets stockés séparément ne sont pas parcourus.

### Édition assistée du fichier

La largeur de l'éditeur brut s'ajuste à la ligne la plus longue du fichier
en laissant de la place à droite. Le séparateur reste déplaçable.
Cliquer sur une ligne Hurl ou y déplacer le curseur au clavier ouvre le
formulaire de la requête à droite. Au clavier, le focus reste dans le fichier.
Sur une ligne vide ou non reconnue, le contour disparaît sans fermer le formulaire.
**Show file only** agrandit l'éditeur en masquant la requête et la réponse sans
effacer le dernier résultat. Revenir sur une ligne reconnue rouvre les panneaux.
Le bouton de disposition ou `Ctrl+J` permet d'empiler le formulaire et la
réponse ou de les placer côte à côte, sans déplacer le fichier à gauche.
Le contour rose relie la ligne à ce formulaire. Par exemple,
cliquer sur la valeur d'un en-tête ouvre **Headers** et place le curseur
dans cette valeur, même si plusieurs en-têtes ont le même nom.
L'icône d'agrandissement à droite de l'URL ouvre la requête dans son propre
onglet, sur la même section. Si cet onglet existe déjà, il est réactivé.

Les modifications du formulaire mettent à jour le texte immédiatement
et sont enregistrées automatiquement. Cliquer à nouveau sur la ligne
entourée pour modifier directement le texte. La bordure du champ suit
la partie cliquée : par exemple, `status`, `==` ou `200` dans une assertion.
Changer de section du formulaire ou cliquer sur une ligne de saisie vide
retire le lien avec la ligne brute sans fermer le formulaire ni la réponse.
Si une saisie ne peut pas être appliquée, la corriger ou utiliser **Discard
edit** pour retrouver le dernier texte valide. **Run** dans la barre d'outils
exécute le fichier en entier après enregistrement. Pour exécuter une requête,
survoler la ligne de sa méthode : **Run request** remplace son numéro de ligne.
Ce bouton ouvre la requête et lance **Send** avec le même réglage **Chain**
que depuis l'arborescence. Les boutons d'exécution de la marge et de
l'arborescence prennent un fond vert au survol.

### Formulaire de requête

| Formulaire | Source Hurl |
| --- | --- |
| Docs et nom de l'entrée | Commentaires au-dessus de la requête, première ligne pour le nom |
| Params, Headers, Cookies | `[Query]`, en-têtes, `[Cookies]` |
| Auth | `[BasicAuth]` ; pour Bearer, ajouter `Authorization` dans Headers |
| Body | JSON, XML, bloc texte, GraphQL, `file,…;` ou syntaxe Hurl brute |
| Form, Multipart | `[Form]`, `[Multipart]` |
| Captures, Asserts, Expected headers | `[Captures]`, `[Asserts]`, version et statut HTTP, corps et en-têtes attendus |
| Options | Section `[Options]` de l'entrée |

Chaque tableau propose une ligne vide. Dès la première saisie dans l'une de
ses cellules, une nouvelle ligne apparaît en dessous, sauf dans **Auth** qui
n'accepte qu'un seul couple utilisateur/mot de passe. Les lignes vides ne
sont ni comptées ni enregistrées. Une bulle rose sur chaque onglet non vide
indique le nombre de lignes renseignées. Utiliser les chevrons pour choisir une
suggestion ou saisir directement le texte Hurl :

- **Params** : noms utilisés dans le fichier et exemples de paramètres libres.
  Les valeurs proposent les variables des fichiers sélectionnés et les captures
  des requêtes précédentes sous la forme `{{nom}}`, jamais leur contenu.
- **Captures** : nom de variable et expression Hurl, par exemple `jsonpath "$.id"`.
- **Asserts** : une ligne par assertion, avec expression (filtres compris),
  opérateur et valeur. Les opérateurs existent aussi sous leur forme négative.
  Laisser la valeur vide pour `exists`, `isInteger`, `not isEmpty`, etc.
  Les valeurs multilignes restent éditables.
- **Options** : seules les options de section non dépréciées sont proposées.
  L'aide à la saisie dépend du type déclaré : booléens, choix, unités de durée,
  minimum numérique ou format attendu.

Le formulaire modifie les lignes concernées en conservant les fins de ligne
du fichier et les commentaires non ciblés. Si le remplacement est ambigu,
utiliser l'éditeur de texte.

### Éditeur Hurl

Dans un fichier, taper `[` pour proposer les sections, `{{` pour les noms de
variables des fichiers sélectionnés, ou le début d'une méthode, d'un en-tête
ou d'une option dans `[Options]`. Dans `[Captures]` et `[Asserts]`, la
complétion propose aussi les expressions Hurl, et dans `[Asserts]`, les
opérateurs. Les suggestions sont locales et
n'affichent pas les valeurs des variables. Utiliser les flèches haut et bas
pour choisir une suggestion, `Tab` ou `Entrée` pour l'accepter et `Échap`
pour fermer la liste. Hors de la liste, `Tab` conserve son rôle d'indentation.

Pour consulter l'aide, laisser la souris sur un élément du fichier pendant
environ une demi-seconde, puis cliquer sur **?**. Par exemple, survoler `201`
dans `status == 201` affiche une aide sur les codes HTTP et les comparaisons
possibles. L'aide reste locale et ne modifie pas le fichier. `Ctrl+Espace`
reste disponible pour demander des complétions pendant la saisie.

La coloration et les suggestions sont des
aides à la saisie. Dans l'éditeur de fichier, `hurlfmt` vérifie la syntaxe à
l'ouverture, à l'enregistrement et après 400 ms sans saisie. Le texte
est transmis sur l'entrée standard, sans exécution HTTP.
Le client affiche la première erreur et souligne sa position quand `hurlfmt`
l'indique. Si l'outil manque, un message signale que le texte n'a pas été vérifié.

À gauche de **Undo** et **Redo**, deux boutons sont propres à la vue fichier :

- **Format file** (pinceau) lance `hurlfmt --in-place` sur une copie temporaire,
  puis enregistre le résultat si le fichier n'a pas changé entre-temps. Un seul
  **Undo** annule le formatage. La vérification automatique ne reformate pas le texte.
- **Show whitespace** (¶) affiche ou masque les espaces (`·`), les tabulations
  (`>`) et les fins de ligne (`↵`) en gris discret, sans modifier le fichier.

### Raccourcis

Utiliser `Ctrl` sous Linux et Windows, `Cmd` sous macOS, sauf pour les suggestions.

Ouvrir la palette avec `Ctrl+Maj+P`, saisir quelques lettres, choisir avec les flèches et valider
avec `Entrée`. `Échap` efface le filtre puis ferme la palette si le filtre est
vide. Les commandes disponibles dépendent de l'onglet actif.

| Raccourci | Action |
| --- | --- |
| `Ctrl+O` | Ouvrir un dossier |
| `Ctrl+P` | Rechercher une requête |
| `Ctrl+Maj+P` | Ouvrir la palette de commandes |
| `Ctrl+Maj+F` | Chercher dans le contenu des fichiers Hurl |
| `Ctrl+Espace` | Proposer des complétions dans l'éditeur (tous systèmes) |
| `Ctrl+Z` | Annuler la dernière modification |
| `Ctrl+Maj+Z` ou `Ctrl+Y` | Rétablir |
| `Ctrl+S` | Enregistrer immédiatement sans attendre les 300 ms |
| `Ctrl+Entrée` | Envoyer ou exécuter |
| `Ctrl+W` | Fermer l'onglet |
| `Ctrl+\` | Afficher ou masquer la barre latérale |
| `Ctrl+J` | Changer l'orientation des panneaux |
| `Ctrl+,` | Préférences |

## Fichiers de variables et préférences

En haut à droite, le sélecteur affiche **no variable files** si aucun fichier
ne s'applique. Cocher un ou plusieurs fichiers `.env` ou cliquer sur
**no variable files** en tête de liste pour tout désélectionner.
Les fichiers hors portée sont grisés. La sélection est mémorisée et partagée
entre les racines ouvertes. Les numéros indiquent l'ordre
d'application : si un nom apparaît dans plusieurs fichiers, le dernier coché
l'emporte. Décocher puis recocher un fichier pour le placer en dernier.

À droite du titre d'un onglet fichier, requête ou runner, **{ }** indique
les fichiers applicables au prochain lancement. Cliquer dessus pour voir
la liste ordonnée, puis sur un fichier pour ouvrir son éditeur. Pour un runner,
un fichier de variables apparaît s'il s'applique à au moins un fichier Hurl
retenu par le filtre.

Une puce jaune dans la cellule **Value** d'un en-tête avertit qu'une valeur
comme `{toto}` sera envoyée telle quelle. Utiliser `{{toto}}` pour substituer
la variable. Hurl UI ne modifie pas la requête.

À la fin d'une exécution, une pastille verte ou rouge juste après le titre de
l'onglet indique le résultat. Au survol, elle pulse doucement et indique le
nombre de requêtes réussies ou en échec, sans compter les redirections comme
des tests supplémentaires. Maintenir le bouton gauche sur la pastille
pendant **500 ms** efface les résultats de cet onglet uniquement, sans
changer d'onglet actif. Relâcher avant ce délai ou sortir de la pastille
annule l'action. La gomme **Clear results** reste accessible en un clic.

Le bouton **{ }** (**Manage variable files**) à gauche du sélecteur ouvre la vue de gestion.
**New variable file** permet de nommer le fichier et de choisir où l'enregistrer ;
**Open variable file** ouvre un fichier existant. Les fichiers `<nom>.env` à la
racine d'un dossier ouvert sont également détectés automatiquement.

- **Global** applique le fichier coché à toutes les requêtes, quelle que soit
  la racine ouverte.
- **Private** limite son utilisation au dossier qui contient le `.env` et à
  ses descendants. La portée suit les déplacements du fichier et remplace
  les anciennes portées personnalisées. Un runner vérifie cette portée
  pour chaque fichier Hurl, même lors d'une exécution depuis un dossier parent.
- Dans le tableau, cliquer sur **Name** pour renommer le fichier, sur son chemin
  (**Path**) pour le déplacer ou directement sur **Private** ou **Global**
  dans la colonne **Scope**. Les deux choix restent visibles, avec la portée
  active en surbrillance. Survoler **Private** indique le dossier concerné.
  À la création, à la duplication et au déplacement, **Browse** démarre dans
  le dossier indiqué dans **Save in**. Sous Linux,
  installer Zenity, KDialog ou YAD pour ce positionnement ; à défaut, le
  sélecteur du bureau s'ouvre à son emplacement habituel.
- Le crayon **Edit** apparaît à côté du nom au survol de la ligne. Il ouvre
  l'éditeur dans le même onglet, à droite de la liste (**Show side by side**)
  ou en dessous (**Stack panels**). La ligne en cours est surlignée. Choisir
  un autre fichier remplace l'éditeur après sauvegarde des modifications.
  Si la saisie est invalide, elle reste visible pour correction.
- Le tableau de l'éditeur est filtrable par nom. Une ligne vide apparaît dès la
  première saisie ; les noms en double sont refusés même si le filtre les masque.
- **Duplicate public variables** copie uniquement les variables publiques.
- **Remove** retire le fichier de l'interface sans toucher au disque. Pour effacer
  aussi le fichier et ses secrets, cocher l'option correspondante puis confirmer
  avec **Delete from disk**.

**Secret** conserve la valeur hors du fichier `.env`, **en clair** dans
`secrets.json` (permissions privées sous Unix). Elle est transmise au processus
Hurl via `HURL_SECRET_<nom>`. Ne pas placer de secrets dans les arguments libres,
les options partagées ou les fichiers versionnés.

Le bouton du thème alterne entre **Light** et **Dark**. Le thème par défaut est
**Light**, y compris pour les anciens profils qui suivaient le système.

La configuration existante est reprise dans `dev.hurlui.desktop` sous le
répertoire de configuration du système (`$XDG_CONFIG_HOME` ou `~/.config` sous
Linux, `%APPDATA%` sous Windows, `~/Library/Application Support` sous macOS).
`state.json` retient les dossiers, les chemins, portées et sélections de fichiers
de variables, les préférences,
l'état de l'arbre (dont le texte du filtre, les modes **`.*`** et **~~abc~~** et la sélection)
et les références des onglets (type, racine, chemin, numéro de requête, onglet actif).
Un verrou interdit deux instances sur la même configuration ;
le deuxième lancement ne ramène pas la première fenêtre au premier plan.

### Options de hurl

Dans **Preferences**, le champ **Hurl binary** indique le chemin détecté
automatiquement. Le survol permet de lire le chemin complet. Saisir un chemin
pour imposer un autre exécutable ou vider le champ pour revenir à la détection.

Dans **Preferences** ou **Options**, saisir une option CLI par ligne, par
exemple `--insecure` ou `--max-time 30s`. Filtrer le catalogue par nom ou
description, puis cliquer sur une option pour l'ajouter à la fin du texte.
Le curseur est placé après le nom pour saisir sa valeur.
Les préférences sont complétées par les fichiers d'options de
chaque dossier, de la racine au dossier courant, puis par celui du fichier :
`api/api.options`, `api/users/users.options`, `api/users/get.hurl.options`.
Une valeur plus locale remplace celle héritée ; les options répétables se
cumulent. Les options réservées à la production des rapports sont gérées
par le client. Les arguments libres sont séparés par des espaces.

Le [catalogue](../hurlui_core/src/options/hurl.json) est généré depuis
[les spécifications](../../docs/spec/options/README.md) avec
`bin/spec/options/generate_all.py`. Le cœur vérifie les options avant de
construire la commande ; `hurl` vérifie les valeurs lors de l'exécution.

## Développement et tests

Le [cœur Rust](../hurlui_core/src) gère fichiers, options, surveillance, stockage
et processus. Le [client](src) utilise directement ce cœur. Les scans et les
exécutions se font en arrière-plan. L'arborescence est virtualisée. Les fichiers
de plus de 2 Mio ne sont pas analysés pendant le scan ; l'éditeur ouvre les
fichiers jusqu'à 20 Mio. Le cœur limite les corps à 20 Mio chacun, avec un
budget de 100 Mio par exécution et de 5 Mio pour les aperçus d'images binaires.
Une exécution de dossier conserve les rapports de tous les fichiers. Les corps
et traces qui dépasseraient le budget cumulé de 256 Mio sont signalés comme
omis, sans supprimer les assertions, en-têtes ou chronologies.

```sh
rustup component add --toolchain 1.100.0 clippy rustfmt
cargo build --locked -p hurl -p hurlfmt
export PATH="$PWD/target/debug:$PATH"
HURL_CORPUS="$PWD/integration" cargo +1.100.0 test --locked --manifest-path packages/hurlui/Cargo.toml --workspace
cargo +1.100.0 clippy --locked --manifest-path packages/hurlui/Cargo.toml --workspace --all-targets
```

Les [tests GPUI Kit](src/workspace/tests.rs) montent la vue de production sans
serveur graphique, avec un profil temporaire. Ils pilotent les raccourcis, la
saisie, la recherche, le catalogue d'options, l'enregistrement, les conflits,
la complétion, l'aide contextuelle, les diagnostics, l'annulation et le rétablissement, les variables,
l'annulation par onglet, la sélection d'un échange HTTP dans la chronologie,
les résultats par fichier d'un dossier, la palette, la restauration et
la confirmation des déplacements. Les tests HTTP
nécessitent le vrai binaire `hurl` et sont ignorés s'il est absent. Le test
de corpus compare la lecture et l'écriture avec `hurlfmt`. Ces tests ne
remplacent pas un essai sur écran avec les pilotes de la plateforme cible.

### Régressions visuelles sous Linux

Les tests graphiques utilisent le moteur de rendu GPUI hors écran avec Mesa
Lavapipe et les polices DejaVu (`mesa-vulkan-drivers` et `fonts-dejavu-core`
sous Ubuntu). Ils s'exécutent séparément, sans serveur graphique :

```sh
export VK_ICD_FILENAMES="$(find /usr/share/vulkan/icd.d -name 'lvp_icd*.json' -print -quit)"
test -f "$VK_ICD_FILENAMES"
cargo +1.100.0 test --locked --manifest-path packages/hurlui/Cargo.toml visual_regression -- --ignored --nocapture
```

Les [références](tests/screenshots) couvrent notamment les vues fichier,
requête, runner et la restauration des éléments manquants. Voir la
[matrice des tests](tests/README.md). Une image vide ou de mauvaise taille échoue.
Le test échoue aussi si au moins 0,5 % des pixels présentent un écart supérieur
à 24 sur un canal RVB. Examiner `tests/screenshots/actual/` (publié par la CI en
cas d'échec). Pour une modification visuelle voulue, relancer la commande
`cargo` avec le préfixe `HURLUI_UPDATE_SCREENSHOTS=1`, contrôler les PNG modifiés
puis relancer sans ce préfixe.

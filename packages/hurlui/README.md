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
`hurlfmt` pour les diagnostics de syntaxe et l'import cURL.

Pour créer les distributions de l'interface dans `packages/hurlui/target/upload/`,
lancer `bin/release/create_hurlui_packages.sh` sous macOS (archive) ou Ubuntu
(archive et paquet Debian), ou `bin/release/create_windows64_hurlui_packages.ps1`
sous Windows (ZIP et installateur). Le paquet Debian recommande `hurl` sans
l'imposer, notamment pour les installations manuelles de la CLI.

- **Linux** : session Wayland ou X11, polices système, pilote Vulkan ou OpenGL
  compatible et portail de bureau pour les sélecteurs de fichiers. Pour diagnostiquer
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
`hurlui --version` affiche la version sans ouvrir de fenêtre ni accéder au
profil. Les jobs de packaging vérifient ainsi le chargement du client livré
dans les archives Linux et macOS, les paquets Debian, le ZIP et l'installation
Windows. Ce contrôle ne teste pas le pilote graphique.

## Utilisation

1. **Open folder** ouvre un ou plusieurs dossiers. **New collection** crée
   un dossier dans le répertoire parent choisi. Le filtre porte sur les chemins,
   les noms, les méthodes et les URL. `Ctrl+P` place le curseur dans le filtre ;
   `Entrée` ouvre la première requête trouvée, ou le premier fichier si aucune
   entrée ne correspond. **Refresh** relit l'arborescence.
2. Survoler un dossier ou la racine d'une collection pour afficher **New file**
   et **New folder** devant son nom. Saisir le nom dans la boîte de dialogue,
   puis valider avec **Create** ou `Entrée`. `Échap` annule la création.
   Pour un fichier, choisir aussi la méthode HTTP (`GET` par défaut). L'extension
   `.hurl` est ajoutée si nécessaire. Le fichier est créé vide et le formulaire
   de la première requête s'ouvre directement : saisir l'URL puis enregistrer.
   L'arborescence efface le filtre, déplie le dossier et défile jusqu'au nouveau
   fichier surligné. Pour ajouter une requête à un fichier existant, le survoler
   et cliquer sur **New request** (`+`) devant son nom.

   Cliquer sur un fichier pour ouvrir le texte et déplier ou replier ses entrées.
   Le chevron déplie le fichier sans ouvrir d'onglet. Pendant une recherche, les
   résultats sont dépliés sans modifier l'état enregistré de l'arborescence.
   Cliquer sur une entrée pour ouvrir son formulaire. Le champ de méthode
   propose une liste et accepte aussi la saisie libre. Les autres actions de la sélection
   (duplication, import cURL, renommage, suppression, options) sont
   sous l'arborescence. **Close folder** retire le dossier de la liste sans
   l'effacer du disque.
3. **Save** écrit l'onglet actif. **Send** enregistre puis exécute une entrée
   (`--from-entry N --to-entry N`). Avec **Chain**, les entrées précédentes
   sont aussi exécutées, pour réutiliser leurs captures. **Run** exécute le
   fichier. Pour lancer un dossier, le survoler et cliquer sur **Run folder**
   devant son nom. Tous les fichiers `.hurl` enregistrés dans ce dossier et
   ses sous-dossiers sont exécutés à la suite, même si le dossier est replié,
   si un filtre est actif ou si un fichier échoue.
   Plusieurs onglets peuvent s'exécuter en parallèle, avec une seule exécution
   par onglet. L'horloge repère les onglets en cours. **Stop**, à côté de
   **Run** ou **Send**, annule uniquement
   l'onglet actif et sa file d'attente. Pour modifier le fichier sur disque,
   attendre la fin des exécutions qui le lisent. Quitter avec confirmation
   arrête toutes les exécutions.
4. **Response** affiche les images, un arbre JSON dépliable (**Tree**) ou
   le JSON indenté (**Formatted**). L'aperçu HTML natif rend notamment les
   titres, paragraphes, listes et tableaux, sans exécuter de JavaScript,
   ouvrir les liens ni charger les images intégrées au document. Il ne
   reproduit pas la mise en page CSS d'un navigateur. Les documents HTML de
   plus de 2 Mio ou de plus de 64 niveaux restent en mode texte, tout comme
   les corps tronqués. **Raw** conserve le texte reçu. Le statut HTTP
   et la taille du corps concernent l'échange sélectionné ; **Passed** ou
   **Failed** et la durée concernent l'exécution du fichier. **Call** change
   d'échange HTTP ; **Previous** et **Next** changent de fichier. Dans une réponse
   JSON ou XML, un clic droit permet de copier le JSONPath ou XPath, seul ou sous
   forme de requête Hurl.

**Timeline** place tous les appels du fichier sur une échelle commune en conservant
les intervalles entre appels. Chaque groupe indique le décalage de départ, le total
et une ligne par phase : DNS, TCP, TLS, préparation, attente du premier octet et
transfert. Les durées inférieures à une milliseconde sont affichées en microsecondes.
Une phase sans mesure est notée **N/A**, sans barre inventée. Cliquer sur un groupe
puis sur **Details** pour consulter la commande cURL et les mesures brutes de Hurl,
ou ouvrir **Response** ou **Headers** pour cet échange.

Faire glisser les séparateurs pour redimensionner la barre latérale et les
panneaux de requête et de réponse. La largeur de la barre latérale est mémorisée.
Un point rose signale un onglet modifié. Survoler les icônes pour lire leur rôle.

### Onglets et déplacements

Au démarrage, Hurl UI rouvre les fichiers et les formulaires enregistrés dans
leur ordre précédent et réactive l'onglet sélectionné s'il existe encore.
Une requête est repérée par son numéro dans le fichier actuel : si les entrées
ont été réordonnées entre deux sessions, vérifier la requête avant l'envoi.
Les fichiers manquants et entrées disparues n'empêchent pas les autres onglets
de s'ouvrir. Aucun envoi n'est déclenché. Les brouillons, les nouveaux formulaires
non enregistrés, les outils et les réponses ne sont pas restaurés.

Dans **Collections**, faire glisser un fichier ou un sous-dossier sur un
dossier de la **même collection**, y compris sa racine. Vérifier la destination
puis choisir **Move** ou **Cancel**. Le fichier `.hurl.options` accompagne son
fichier `.hurl` ; un dossier est déplacé avec tout son contenu. Les onglets
ouverts suivent le nouveau chemin. Les conflits de noms bloquent l'opération.
Enregistrer les documents concernés et arrêter les exécutions au préalable.
Les chemins relatifs à l'intérieur des requêtes ne sont pas réécrits et les
options héritées peuvent changer dans le nouveau dossier.

### Résultats d'un dossier

**Folder run** affiche la progression, les réussites, les échecs et la durée
cumulée. Chaque ligne indique le chemin relatif du fichier et son état.
Cliquer sur un fichier terminé pour consulter ses réponses, en-têtes,
chronologies, tests et traces comme après une exécution individuelle.
La sélection reste stable pendant que les fichiers suivants s'exécutent.
**Stop** interrompt le fichier en cours et marque les fichiers restants
**Skipped**. Les résultats restent disponibles jusqu'à la prochaine exécution
du dossier ou la fermeture de son onglet.

### Recherche dans les collections

Contrairement au filtre de l'arborescence, **Search collections** cherche
dans le contenu enregistré des fichiers `.hurl` des collections ouvertes,
y compris les dossiers repliés. Saisir du texte puis valider avec `Entrée`.
La recherche est littérale, sans distinction de casse, et affiche les
500 premières lignes correspondantes. Cliquer sur un résultat pour ouvrir
et sélectionner la ligne. Les brouillons, fichiers d'environnement et
secrets stockés séparément ne sont pas parcourus.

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

Ajouter une ligne, puis utiliser les chevrons pour choisir une suggestion ou
saisir directement le texte Hurl :

- **Params** : noms utilisés dans le fichier et exemples de paramètres libres.
  Les valeurs proposent les variables de l'environnement actif et les captures
  des requêtes précédentes sous la forme `{{nom}}`, jamais leur contenu.
- **Captures** : nom de variable et expression Hurl, par exemple `jsonpath "$.id"`.
- **Asserts** : une ligne par assertion, avec expression (filtres compris),
  opérateur et valeur. Les opérateurs existent aussi sous leur forme négative.
  Laisser la valeur vide pour `exists`, `isInteger`, `not isEmpty`, etc.
  Les valeurs multilignes restent éditables.
- **Options** : seules les options de section non dépréciées sont proposées.
  L'aide à la saisie dépend du type déclaré : booléens, choix, unités de durée,
  minimum numérique ou format attendu.

Le formulaire ne réécrit que l'entrée éditée. Il conserve les fins de ligne du
fichier mais peut normaliser la mise en forme et supprimer des commentaires
internes à l'entrée. Pour les conserver à l'identique, éditer le fichier en texte.
Un changement sur disque qui entre en conflit avec un brouillon bloque son
enregistrement : copier le brouillon avant de fermer et rouvrir l'onglet.

### Éditeur Hurl

Dans un fichier, taper `[` pour proposer les sections, `{{` pour les noms de
variables de l'environnement actif, ou le début d'une méthode, d'un en-tête
ou d'une option dans `[Options]`. Dans `[Captures]` et `[Asserts]`, la
complétion propose aussi les expressions Hurl, et dans `[Asserts]`, les
opérateurs. Les suggestions sont locales et
n'affichent pas les valeurs des variables. Utiliser les flèches et `Entrée`
pour accepter une suggestion, `Échap` pour fermer la liste.

Les boutons **Fold sections** et **Unfold sections** replient ou déplient les
sections sans modifier le fichier. La coloration et les suggestions sont des
aides à la saisie. Dans l'éditeur de fichier, `hurlfmt` vérifie la syntaxe à
l'ouverture, à l'enregistrement et après 400 ms sans saisie. Le brouillon
est transmis sur l'entrée standard, sans enregistrement ni exécution HTTP.
Le client affiche la première erreur et souligne sa position quand `hurlfmt`
l'indique. Si l'outil manque, un message signale que le texte n'a pas été vérifié.

### Raccourcis

Utiliser `Ctrl` sous Linux et Windows, `Cmd` sous macOS, sauf pour les suggestions.

Dans la palette, saisir quelques lettres, choisir avec les flèches et valider
avec `Entrée`. `Échap` efface le filtre puis ferme la palette si le filtre est
vide. Les commandes disponibles dépendent de l'onglet actif.

| Raccourci | Action |
| --- | --- |
| `Ctrl+O` | Ouvrir un dossier |
| `Ctrl+P` | Rechercher une requête |
| `Ctrl+Maj+P` | Ouvrir la palette de commandes |
| `Ctrl+Maj+F` | Chercher dans le contenu des fichiers Hurl |
| `Ctrl+Espace` | Proposer des complétions dans l'éditeur (tous systèmes) |
| `Ctrl+S` | Enregistrer |
| `Ctrl+Entrée` | Envoyer ou exécuter |
| `Ctrl+W` | Fermer l'onglet |
| `Ctrl+\` | Afficher ou masquer la barre latérale |
| `Ctrl+J` | Changer l'orientation des panneaux |
| `Ctrl+,` | Préférences |

## Environnements et préférences

Un environnement est un fichier `<nom>.env` à la racine du dossier ouvert,
au format `--variables-file` de Hurl. Le bouton **Secret** conserve la valeur
hors du dossier. Les secrets sont stockés **en clair** dans `secrets.json`
(permissions privées sous Unix), puis transmis au processus Hurl par son
environnement. Ne pas placer de secrets dans les arguments libres, les options
partagées ou les fichiers versionnés.

Dans **Edit environment**, filtrer les variables par nom, sans rechercher
dans les valeurs. Le compteur de secrets porte sur tout l'environnement.
L'enregistrement refuse les noms en double, même si le filtre masque l'une
des lignes. **Duplicate public variables** crée et active un nouvel
environnement à partir des variables publiques enregistrées ; les secrets
ne sont pas copiés et un environnement existant n'est jamais remplacé.

La configuration existante est reprise dans `dev.hurlui.desktop` sous le
répertoire de configuration du système (`$XDG_CONFIG_HOME` ou `~/.config` sous
Linux, `%APPDATA%` sous Windows, `~/Library/Application Support` sous macOS).
`state.json` retient les dossiers, les environnements actifs, les préférences,
l'état de l'arbre et les références des onglets (collection, chemin, numéro
éventuel de requête et sélection). Un verrou interdit deux instances sur la même configuration ;
le deuxième lancement ne ramène pas la première fenêtre au premier plan.

### Options de hurl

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
la complétion, le pliage, les diagnostics de brouillons, les variables,
l'annulation par onglet, la sélection d'un échange HTTP dans la chronologie,
les résultats par fichier d'un dossier, la palette, la restauration et
la confirmation des déplacements. Les tests HTTP
nécessitent le vrai binaire `hurl` et sont ignorés s'il est absent. Le test
de corpus compare la lecture et l'écriture avec `hurlfmt`. Ces tests ne
remplacent pas un essai sur écran avec les pilotes de la plateforme cible.

### Régressions visuelles sous Linux

Le test graphique utilise le moteur de rendu GPUI hors écran avec Mesa
Lavapipe et les polices DejaVu (`mesa-vulkan-drivers` et `fonts-dejavu-core`
sous Ubuntu). Il s'exécute séparément, sans serveur graphique :

```sh
export VK_ICD_FILENAMES="$(find /usr/share/vulkan/icd.d -name 'lvp_icd*.json' -print -quit)"
test -f "$VK_ICD_FILENAMES"
cargo +1.100.0 test --locked --manifest-path packages/hurlui/Cargo.toml visual_regression -- --ignored --nocapture
```

Les [références](tests/screenshots) couvrent la palette sombre en 1280×800
et l'accueil clair en 800×480. Une image vide ou de mauvaise taille échoue.
Le test échoue aussi si au moins 0,5 % des pixels présentent un écart supérieur
à 24 sur un canal RVB. Examiner `tests/screenshots/actual/` (publié par la CI en
cas d'échec). Pour une modification visuelle voulue, relancer la commande
`cargo` avec le préfixe `HURLUI_UPDATE_SCREENSHOTS=1`, contrôler les deux PNG
puis relancer sans ce préfixe.

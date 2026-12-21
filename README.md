# 🦅 FalconGit

Client Git de bureau **natif, rapide et autonome**, écrit en Rust, qui reprend l'ergonomie et les
fonctionnalités de GitKraken — **sans aucune fonction cloud ni IA intégrée** (un serveur **MCP** optionnel
permet en revanche de piloter FalconGit depuis votre propre client : Claude, Cursor, VS Code…). L'application tient dans
**un seul exécutable** (`FalconGit.exe` sous Windows, ~13 Mo) : pas d'installateur, pas d'Electron,
pas de runtime, pas de DLL à côté.

- Interface : [egui](https://github.com/emilk/egui) 0.37 (rendu GPU OpenGL, mode immédiat), police
  **Google Sans Flex** et icônes **Material Symbols Rounded** embarquées (licences OFL / Apache 2.0 dans `assets/fonts/`)
- Moteur Git : [libgit2](https://libgit2.org) via `git2` (compilé et lié statiquement, OpenSSL/libssh2 inclus)
- Connecteurs : API REST (jetons personnels) via `ureq` + rustls

## Fonctionnalités

### Dépôts
- Onglets multiples (un dépôt par onglet), réorganisables par glisser-déposer (ou Ctrl+Maj+Page préc. / Page suiv.), restaurés au démarrage dans le même ordre, dépôts récents
- Ouvrir / **Cloner** (HTTPS ou SSH, sous-modules récursifs, navigateur des dépôts de vos comptes
  GitHub / GitLab / Bitbucket / Azure DevOps) / **Initialiser** (branche par défaut, gabarits `.gitignore`,
  licences MIT / Apache-2.0 / GPL-3.0 / BSD-3 / ISC / Unlicense, README)
- Surveillance du système de fichiers (rafraîchissement automatique), **auto-fetch** périodique

### Graphe de commits
- Graphe coloré par lanes façon GitKraken (coudes arrondis, nœuds de merge, de stash et HEAD)
- **Avatars** des auteurs (Gravatar, ou GitHub pour les adresses `noreply`) dans un anneau à la couleur
  de la branche, avec cache disque de 7 jours et initiales en repli (désactivable dans Préférences › UI)
- Colonnes **Branche/Tag · Graphe · Message · Auteur · Date · SHA** redimensionnables / masquables
- Pastilles de branches (local + distant fusionnés), tags, HEAD détaché, « +N » avec infobulle
- Ligne **// WIP** avec des pastilles de couleur pour les fichiers modifiés, ajoutés et supprimés (aussi en tête de la liste des fichiers) ; le commit actuellement checkout (HEAD) garde un léger
  fond pour savoir où l'on en est d'un coup d'œil
- **Indicateur de progression circulaire** pendant une action (push, pull, fetch, merge, rebase, checkout,
  actions par glisser-déposer…) : pastille flottante au-dessus de la vue centrale avec l'action, sa progression
  et sa durée, et anneau à la place de l'icône des boutons Pull / Push (proportionnel quand Git donne un
  pourcentage ou un nombre d'objets)
- Rendu virtualisé (seules les lignes visibles sont dessinées) — 20 000 commits par défaut, « charger plus »
- Recherche (Ctrl+F) par message, auteur, e-mail ou SHA ; navigation clavier ↑/↓
- Sélection de deux commits (Ctrl/Maj+clic) pour **comparer**
- Masquer / « solo » des branches

### Panneau gauche
Branches locales (arborescence par dossiers `feature/…`, ahead/behind), remotes, **Pull Requests**,
**Issues** (fournisseur Git + Jira/Trello), tags, stashes, sous-modules, worktrees, Git Flow,
filtre global. Double-clic = checkout ; clic droit = menus contextuels complets.
Double-cliquer une branche distante (`origin/develop`) crée la branche locale qui la suit, ou, si elle
existe déjà et n'est qu'en retard, la **remonte** au niveau de l'origine (fast-forward) ; une branche
locale avec des commits non poussés ou divergente est laissée intacte et le message le signale.
Le panneau se **replie** en une bande d'icônes avec compteurs (bouton en haut à droite du filtre).

Glisser-déposer d'une branche A sur une branche B dans le graphe : les actions dans le sens du geste
viennent en premier (**Merge A into B** — en basculant sur B si besoin —, Rebase A onto B, Fast-forward
B to A), puis le sens inverse, le rebase interactif, le **push vers la branche distante**, le reset et la
pull request. Une branche **distante** comme cible propose *Push A to origin/B* puis *Merge A into B*
(dans la branche locale B, créée ou mise à jour depuis `origin/B`). L'étiquette **HEAD** d'un HEAD
détaché se glisse aussi : push de ce commit vers une branche distante, merge ou fast-forward d'une
branche locale ou distante. Survoler les étiquettes d'un commit
déploie toutes ses branches/tags pour pouvoir glisser celle que l'on veut.

### Panneau de droite
- Détails du commit : message, auteur/committer, signature, parents, fichiers (vue chemin ou arbre, +/−),
  case **View all files** (arborescence complète du commit)
- **Zone de staging** : fichiers non indexés / indexés / en conflit, stage/unstage par fichier ou dossier,
  tout indexer, discard, ignorer (`.gitignore`), stash d'un fichier, résumé + description,
  compteur de longueur, **amend**, Ctrl+Entrée pour commiter ; interrupteur **Push after commit** (mémorisé) qui
  pousse la branche juste après le commit vers son upstream (affiché à côté), ou ouvre le choix du remote si
  elle n'en a pas ; Ctrl+Maj+Entrée = commit + push ponctuel
- **Édition directe d'un fichier** : clic droit › **Edit file** (premier choix du menu) sur un fichier modifié,
  indexé ou en conflit, ou **Edit file (working copy)** sur un fichier d'un commit ; éditeur intégré avec
  Ctrl+S pour enregistrer et Revert

### Diff
- Modes **Hunk**, **Inline** (fichier complet) et **Split** (côte à côte), lignes complètes avec défilement horizontal
- Vue **Split** : deux moitiés de même largeur, chacune avec sa propre barre de défilement horizontal (numéros de ligne fixes) ; défilement des deux côtés lié par défaut, désactivable avec le bouton 🔗 de l'en-tête
- **Coloration syntaxique** (Rust, C/C++/C#/Java/JS/TS/Go/Kotlin/Swift…, Python, shell, Ruby, SQL, HTML/XML, CSS, JSON/YAML/TOML)
  par-dessus le fond vert / rouge des ajouts / suppressions
- Surlignage intra-ligne des mots modifiés
- **Stage / unstage / discard partiel, façon GitKraken**, dans les trois modes :
  - **une ligne** : au survol d'une ligne modifiée, bouton **+** (stage) et corbeille (discard), ou **−** (unstage)
    dans le diff indexé
  - **un bloc** (suite de lignes modifiées) : au survol, barre d'accent sur le bloc et boutons **Stage block** /
    **Discard block** (ou **Unstage block**) à sa droite ; en mode Hunk, boutons **Stage / Discard / Unstage Hunk**
  - **une sélection** : clic sur les numéros de ligne, glisser dessus ou Maj+clic pour une plage (en Split, la
    sélection reste du côté où elle a commencé), puis barre flottante « Stage / Discard N lines » ; Échap vide
    la sélection
  - clic droit sur une ligne : toutes les actions (ligne, bloc, hunk, sélection) et « Copy line » ;
    confirmation avant un discard ; plusieurs hunks sont appliqués en une seule opération
- Historique du fichier (avec suivi des renommages) et **blame**
- **Ignore whitespace** (dans la liste des fichiers et dans le diff) : masque les fichiers dont seuls les
  espaces, les fins de ligne (CRLF / LF) ou le mode (bit exécutable) changent — badges `EOL` / `WS` / `MODE`,
  ligne « N fichier(s) masqué(s) » avec actions (stage, discard), et diff calculé en ignorant les espaces
- Fins de ligne affichées (pastilles `CRLF` / `LF`), espaces et tabulations visibles (`·` / `→`) quand seuls
  eux changent, bandeau « File mode changed 100644 → 100755 » avec un bouton pour poser `core.fileMode = false`

### Comparaison d'images et de vidéos
Une image ou une vidéo modifiée s'ouvre en comparaison visuelle au lieu du diff texte (working copy,
index, commit, pull request) :
- **Côte à côte**, **Balayage** (*Swipe* : un séparateur à glisser montre l'ancienne version à gauche et la
  nouvelle à droite), **Fondu** (*Onion skin* : opacité réglable de la nouvelle version) et **Différence**
  (pixels modifiés en couleur sur une copie atténuée, avec une **tolérance** réglable pour ignorer le bruit de
  compression).
- Les zones modifiées sont **encadrées** dans toutes les vues ; pourcentage et nombre de pixels changés,
  zone englobante, écart maximal, changement de dimensions signalé.
- Zoom à la molette (autour du pointeur), déplacement à la souris, double-clic : ajuster / 1:1 ; fond
  damier, sombre ou clair pour la transparence ; **couleur du pixel survolé** dans les deux versions.
- Formats : PNG, JPEG, GIF, BMP, WebP, ICO, TIFF, TGA, QOI, PNM. Les fichiers **Git LFS** sont lus depuis le
  stockage LFS local (un objet non téléchargé est signalé).
- **Vidéos** (MP4, MOV, WebM, MKV, AVI…) : propriétés comparées (durée, résolution, images/s, codec, débit,
  audio), images comparées à n'importe quel instant (barre de temps, image par image) avec les mêmes vues,
  et **analyse** des deux vidéos qui montre sur la barre de temps où elles diffèrent (clic pour s'y rendre).
  Utilise le `ffmpeg` / `ffprobe` installé sur le poste (PATH, ou chemin dans Préférences → Advanced).

### Opérations Git
Checkout (branches, branches distantes avec suivi, commits, tags), créer / renommer / supprimer des
branches (y compris sur le remote), upstream, fast-forward, **merge** (ff / no-ff / ff-only),
**rebase**, **rebase interactif** (pick, reword, squash, fixup, drop, réordonnancement par glisser-déposer —
exécuté en mémoire : en cas de conflit rien n'est modifié), cherry-pick, revert, reset soft/mixed/hard,
tags légers / annotés (+ push / suppression distante), stash (message, fichiers non suivis, keep-index),
apply / pop / drop, remotes (ajout depuis la liste des forks), sous-modules, worktrees, **Git Flow**
(init, start/finish feature/release/hotfix), **Git LFS** (via `git lfs`), édition du dernier message,
restauration d'un fichier à un commit.

- **Fetch / Pull (ff si possible, ff-only, rebase) / Push** (avec choix de l'upstream, proposition de
  force push en cas de rejet), suppression de branches distantes
- **Undo / Redo** (commit, checkout, création/suppression de branche, tag, reset, merge, discard…)
- **Résolution de conflits** intégrée ou outil externe ; abort / continue / skip
  - les deux versions côte à côte, alignées, titrées avec les **vrais noms** : branche courante et branche
    fusionnée (merge), branche cible et branche rebasée (rebase), commit cherry-pické ou annulé (revert)
  - une case à cocher par conflit **et par ligne** pour composer le résultat (l'ordre suit les clics),
    case d'en-tête pour prendre un côté dans tous les conflits, navigation entre conflits (Alt+↑ / Alt+↓)
  - résultat éditable en dessous, numéroté, chaque ligne teintée selon sa provenance ; les modifications
    manuelles sont conservées quand on change un choix
- Signature des commits **GPG ou SSH**
- Profils d'identité multiples

### Authentification
**Réutilise les identifiants déjà enregistrés sur la machine**, comme git et GitKraken : helpers
`git credential` (Git Credential Manager…) puis **Gestionnaire d'identifiants Windows**
(entrées `git:https://…`). Ensuite : agent SSH, clé configurée ou clés par défaut (`id_ed25519`, `id_ecdsa`, `id_rsa`), phrases de passe
demandées à la volée, vérification `known_hosts` avec confirmation des nouveaux hôtes, helpers de
credentials Git, jetons des intégrations, invite utilisateur/mot de passe avec mémorisation.
Option pour utiliser le `git` du système (et donc Git Credential Manager) pour les opérations réseau.
Génération de clé SSH ed25519 et **ajout de la clé publique à votre compte** GitHub/GitLab/Bitbucket.

### Connecteurs (sans cloud intermédiaire)
| Service | Dépôts / clone | Pull Requests | Issues | Clé SSH |
|---|---|---|---|---|
| GitHub & GitHub Enterprise | ✔ | liste, détail, checks, reviews, commentaires, approbation, merge (merge/squash/rebase), fermeture, création, checkout (forks inclus) | ✔ | ✔ |
| GitLab & GitLab Self-Managed | ✔ | ✔ (merge requests) | ✔ | ✔ |
| Bitbucket Cloud | ✔ | ✔ | ✔ | ✔ |
| Bitbucket Server / Data Center | ✔ | ✔ | — | ✔ |
| Gitea & Forgejo (auto-hébergé, Codeberg) | ✔ | ✔ (liste, détail, statuts CI / Gitea Actions, reviews, commentaires, approbation, merge / squash / rebase, fermeture, création, brouillons `WIP:`) | ✔ | ✔ |
| Azure DevOps | ✔ | ✔ | Work items | (page web) |
| Jira (Cloud / Server) | — | — | ✔ (projets, commentaires, création, branche depuis issue) | — |
| Trello | — | — | ✔ (tableaux, cartes) | — |

Les jetons sont stockés localement (chiffrés avec DPAPI sous Windows, fichier `0600` ailleurs) et ne sont
envoyés qu'au service configuré.

**Serveurs internes (on-premise)** : l'adresse peut comporter un port et un sous-chemin
(`git.corp.local:3000`, `intranet.corp/gitea`) ; `http://` est accepté pour un serveur sans HTTPS. Les
dépôts sont reconnus quel que soit le port de leur remote (HTTPS ou SSH). Les certificats signés par une
autorité installée sur le poste sont acceptés ; pour un certificat auto-signé, l'option *Accept a
self-signed certificate* (Gitea, GitHub Enterprise, GitLab Self-Managed, Bitbucket Server, Jira) désactive la
vérification pour ce serveur seulement (API et clone / fetch / push HTTPS ; avec l'option « git du système »,
c'est la configuration de git qui s'applique). Les redirections du serveur (dépôt renommé ou transféré) sont
suivies en gardant le jeton sur le même serveur, et un sous-chemin perdu derrière un reverse proxy est rétabli.
Un 404 est expliqué (dépôt introuvable ou invisible avec ce jeton, pull requests / issues désactivées).

Les comptes se modifient sur place (*Edit* : adresse, utilisateur, jeton, certificat) puis sont testés à nouveau.

**Vue pull request** : section *Changes* avec les **commits** et les **fichiers modifiés** de la PR, calculés depuis
les branches du dépôt (*Fetch* récupère la branche, forks inclus). Un clic sur un fichier ouvre le diff du code de
la PR, un clic sur un commit affiche ses fichiers dans le panneau de droite (double-clic : le montre dans le
graphe), un clic sur la branche source liste toutes les modifications à droite. Fermer le diff ramène à la PR.

### Mises à jour automatiques
FalconGit consulte la dernière release GitHub du dépôt (`repository` de `Cargo.toml`) au démarrage,
**toutes les heures** et quand la fenêtre reprend le focus (au plus toutes les 10 minutes), même s'il
reste ouvert en arrière-plan. Les requêtes sont conditionnelles (ETag) : une réponse inchangée ne
compte pas dans le quota de l'API GitHub. En cas d'échec, nouvel essai après 5 minutes, puis délai croissant.

Quand une version plus récente existe, une **carte** apparaît en bas à droite (*Install and restart*,
*What's new*, *Later*) et un bouton **Update x.y.z** reste dans la barre d'onglets. *Install and restart*
télécharge l'exécutable de la plateforme, vérifie son **SHA-256** (publié par GitHub), remplace
l'exécutable en place et relance l'application. Les notes de version listent les commits depuis la
release précédente. « Skip this version » ignore une version ; Préférences › About permet de vérifier
manuellement ou de désactiver la vérification. Le dépôt est public : aucun jeton n'est nécessaire.
Pour un dépôt privé, l'updater utilise le jeton du compte GitHub connecté dans Intégrations ou un jeton
dédié (scope `repo`) saisi dans Préférences › About ; un jeton refusé par GitHub est ignoré et la
requête refaite sans jeton.

En ligne de commande : `falcongit --update-check` / `falcongit --self-update` (jeton via
`FALCONGIT_GITHUB_TOKEN`).

### Serveur MCP (Model Context Protocol)
`FalconGit --mcp` démarre un serveur MCP (JSON-RPC sur stdio) : un client comme **Claude Desktop**,
**Claude Code**, Cursor ou VS Code peut alors lire vos dépôts et exécuter des actions Git avec le moteur et
les identifiants de FalconGit — et surtout **diagnostiquer puis résoudre** les situations bloquées.

- **Lecture** : `repo_status`, `suggest_actions` (diagnostic + actions proposées), `log`, `show_commit`, `diff`,
  `list_branches` / `tags` / `stashes` / `remotes`, `read_file`, `blame`, `file_history`, `search_commits`,
  `reflog`, `get_conflicts` (blocs ours / base / theirs de chaque fichier), `list_repositories`
- **Écriture** : `stage`, `unstage`, `commit`, `checkout`, `create_branch`, `rename_branch`, `set_upstream`,
  `merge`, `rebase`, `cherry_pick`, `revert`, `reset`, `stash_save`, `stash_apply`, `create_tag`,
  **`resolve_conflict`** (ours / theirs / union / contenu fusionné), **`continue_operation`**,
  **`abort_operation`**, `skip_rebase_commit`
- **Réseau** : `fetch`, `pull`, `push` · **Destructif** : `discard`, `reset --hard`, push forcé,
  `delete_branch`, `delete_tag`, `stash_drop`
- Prompts prêts à l'emploi : *fix_repository*, *resolve_conflicts*, *write_commit_message*

Préférences › **MCP server** règle les permissions (écriture, réseau, destructif — ce dernier désactivé par
défaut) et fournit la configuration à copier :

```bash
claude mcp add falcongit -- "C:\Program Files\FalconGit\FalconGit.exe" --mcp
```

```json
{ "mcpServers": { "falcongit": { "command": "C:\\Program Files\\FalconGit\\FalconGit.exe", "args": ["--mcp"] } } }
```

Le dépôt utilisé est, dans l'ordre : l'argument `repo` de l'outil, `--repo <chemin>`, le répertoire courant
du client, puis l'onglet actif de FalconGit. Options : `--read-only`, `--allow-destructive`.

### Polices et rendu (Préférences → Fonts & rendering)
- **Police de l'interface** et **police du code** (diff, blame, merge tool, éditeur, terminal) : polices intégrées
  ou n'importe quelle police installée sur le système (liste avec recherche et suggestions : Segoe UI, Inter,
  JetBrains Mono, Cascadia Code, Consolas, Fira Code, SF Mono…), graisse Regular / Medium
- **Moteur de texte** (Windows) : *Built-in* (rasteriseur egui, identique sur tous les OS), *Windows — sharp*
  (DirectWrite en mode GDI : tailles et positions sur des pixels entiers, hinting complet, le rendu le plus net,
  comme les applications Windows classiques) ou *Windows — natural* (DirectWrite naturel, comme les applications
  Windows modernes). Les glyphes sont rendus par Windows avec le gamma et le contraste du réglage ClearType de
  l'utilisateur (anticrénelage en niveaux de gris) ; bouton **Windows look** = Segoe UI + Cascadia Mono / Consolas
  + moteur Windows en un clic
- **Hinting** (Off / Light / Normal / Full), **contraste du texte** (Auto / Thin / Bold / gamma personnalisé),
  positionnement sous-pixel, alignement du texte sur les pixels — avec aperçu en direct
- **Anticrénelage** des formes (activable, largeur du bord réglable), alignement des traits sur les pixels,
  **MSAA** 2× / 4× / 8×
- Si les options GPU empêchent le démarrage (MSAA non supporté…), FalconGit se relance avec les valeurs par défaut
- Les icônes Material Symbols sont placées dans la zone d'usage privé supplémentaire (U+F0000+) pour ne pas
  entrer en conflit avec les polices système qui utilisent la zone privée du BMP (Inter, Nerd Fonts…)

### Carte graphique (Préférences → Advanced)
- **Carte graphique** : *Auto* (par défaut, le système choisit), *Haute performance* (GPU dédié) ou
  *Économie d'énergie* (GPU intégré), avec le nom des cartes détectées et la carte réellement utilisée
  (« In use now », lu depuis OpenGL)
- Windows : FalconGit écrit le réglage graphique par application de Windows (Paramètres › Affichage ›
  Graphiques, prioritaire sur le panneau NVIDIA / AMD) pour son exécutable ; *Auto* retire ce réglage s'il a été
  posé par FalconGit. Linux : délestage PRIME (`DRI_PRIME`, ou les variables d'offload NVIDIA), sauf si ces
  variables sont déjà définies
- **Accélération GPU** (préférée / requise / logicielle), **VSync**, dithering et un bouton de réinitialisation
  des options graphiques ; tout s'applique au prochain démarrage (bouton « Restart now »), et les options sont
  remises par défaut automatiquement si FalconGit ne démarre plus avec

### Divers
Barre de titre fusionnée avec les onglets (réduire / agrandir / fermer, déplacement et redimensionnement de la
fenêtre). Palette de commandes floue (**Ctrl+P** : commandes, branches, fichiers, dépôts récents), **terminal intégré**
(ConPTY sous Windows), thèmes sombre / clair / système, zoom, préférences complètes, raccourcis clavier,
outils externes (éditeur, diff, merge, terminal), journal d'activité, notifications.

### Stabilité
- Une erreur interne dans une tâche de fond est interceptée et affichée, l'application continue. Les erreurs sont
  notées dans `crash.log` (dossier de configuration), et un plantage est signalé au démarrage suivant.
- Réglages : une valeur illisible (écrite par une version plus récente, par exemple) ne réinitialise que son entrée ;
  le fichier d'origine est conservé sous `settings.unreadable.json`.
- Au repos, la fenêtre n'est pas redessinée ; les fichiers ignorés par Git (sorties de compilation…) ne déclenchent
  aucun rafraîchissement. `FALCONGIT_DEBUG_REPAINT=1` affiche la cause de chaque image dessinée.

## Raccourcis principaux

| Raccourci | Action |
|---|---|
| Ctrl+P | Palette de commandes |
| Ctrl+T / Ctrl+W / Ctrl+Tab | Nouvel onglet / fermer / onglet suivant |
| Ctrl+Maj+Page préc. / Page suiv. | Déplacer l'onglet actif à gauche / à droite |
| Ctrl+O | Ouvrir un dépôt |
| Ctrl+F | Rechercher des commits |
| Ctrl+Shift+F / L / K | Fetch / Pull / Push |
| Ctrl+B | Nouvelle branche |
| Ctrl+Shift+S / U | Tout indexer / tout désindexer |
| Ctrl+Entrée | Commit |
| Ctrl+Z / Ctrl+Y | Undo / Redo |
| Ctrl+J / Ctrl+K | Panneau gauche / droit |
| Ctrl+\` | Terminal intégré |
| Ctrl+= / Ctrl+- / Ctrl+0 | Zoom |
| F5 | Rafraîchir |

## Compiler

Prérequis : Rust stable (1.85+), un compilateur C (MSVC sous Windows), `perl` et `make` sous Linux
(pour OpenSSL statique).

```bash
cargo build --release
```

L'exécutable se trouve dans `target/release/` (`falcongit.exe` sous Windows). Le CRT est lié
statiquement (`.cargo/config.toml`), l'exécutable Windows ne dépend que de DLL système.

Cross-compilation Windows depuis Linux (MinGW) :

```bash
rustup target add x86_64-pc-windows-gnu
```

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

Le workflow GitHub Actions `.github/workflows/build.yml` exécute les tests puis produit
`FalconGit-windows-x64.exe` et `FalconGit-linux-x64` (le build macOS est désactivé pour le moment,
il suffit de décommenter son entrée dans la matrice pour le réactiver). Une release GitHub
contenant ces binaires est publiée quand on pousse un tag `v*`, ou quand un commit poussé contient
`[release]` dans son message (tag `v<version de Cargo.toml>`).

Sous Linux, l'exécution nécessite les bibliothèques X11/Wayland habituelles (`libxkbcommon-x11`, `libGL`).

## Architecture

```
src/
├── main.rs              point d'entrée, fenêtre, icône
├── app.rs               onglets, boucle de messages, raccourcis, prompts d'authentification
├── tab.rs               état d'un dépôt + toutes les opérations (asynchrones) + undo/redo
├── jobs.rs              exécution en arrière-plan (threads) → closures appliquées sur le thread UI
├── settings.rs          préférences persistantes (JSON) · secrets.rs (DPAPI / obfuscation)
├── theme.rs             palettes sombre / claire, couleurs des lanes
├── templates.rs         gabarits .gitignore / licences
├── mcp.rs               serveur MCP (stdio) : outils git, diagnostic, résolution de conflits
├── updater.rs           mises à jour depuis les releases GitHub
├── avatars.rs           avatars Gravatar / GitHub (téléchargement, cache disque, textures)
├── gpu.rs               choix de la carte graphique (préférence Windows / PRIME Linux), détection des GPU
├── syntax.rs            coloration syntaxique légère des diffs et du blame
├── git/                 couche Git (libgit2)
│   ├── graph.rs         parcours des commits + layout des lanes O(n)
│   ├── diff.rs          diffs, patchs partiels (stage/unstage/discard de lignes)
│   ├── ops.rs           commit, branches, merge, rebase, cherry-pick, tags, stash, git-flow, conflits…
│   ├── remote.rs        fetch / pull / push / clone, credentials, known_hosts
│   ├── history.rs       blame, historique de fichier, rebase interactif en mémoire
│   ├── conflict.rs      parseur de marqueurs de conflit + fusion 3-way
│   ├── status.rs repo.rs cli.rs model.rs util.rs
├── integrations/        GitHub, GitLab, Bitbucket (Cloud/Server), Azure DevOps, Jira, Trello
└── ui/                  vues egui (graphe, panneaux, diff, merge tool, rebase, palette, préférences…)
```

Toutes les opérations Git et réseau tournent hors du thread d'interface : l'UI reste fluide même sur
de très gros dépôts. Le graphe est calculé en une passe linéaire et seules les lignes visibles sont dessinées.

## Tests

```bash
cargo test
```

## Licence

MIT

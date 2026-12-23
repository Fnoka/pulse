# Pulse — centre de contrôle personnel (Windows 10/11)

Application de bureau native : activité Shopify, finances personnelles, agenda, performances du PC et contrôle multimédia, dans une interface sombre « Liquid Glass ».

## Architecture

| Couche | Technologie | Rôle |
|---|---|---|
| Interface | React 18 + TypeScript + Vite, framer-motion | 7 pages, graphiques SVG maison, animations |
| Pont sécurisé | IPC Tauri 2 + *capabilities* | Seules les commandes déclarées sont appelables ; CSP stricte |
| Backend | Rust (Tauri 2) | Accès Windows, stockage, réseau |
| Stockage | SQLite (WAL) dans `%APPDATA%\app.pulse.dashboard\pulse.db` | Finances, agenda, préférences |
| Secrets | Gestionnaire d'identification Windows (`keyring`) | Secret client / jeton Shopify — jamais en base, jamais exportés |
| Installateur | NSIS (`.exe`) | Installation par utilisateur, désinstallation propre, mises à jour signées |

```
src/                    interface React
  pages/                Home, Business, Finances, Agenda, Friends (Messages), PC, Media, Settings
  components/           verre, graphiques, contrôles, lecteur
  lib/                  IPC, état global, formats, catalogues, démo (signalée)
src-tauri/src/
  lib.rs                démarrage, zone de notification, fenêtre, commandes
  db.rs                 SQLite + migrations
  finance.rs            transactions, budgets, synthèses, import CSV
  agenda.rs             événements + boucle de rappels (notifications natives)
  shopify.rs            client credentials / jeton, GraphQL Admin, ShopifyQL, repli commandes
  jarvis/               assistant : consultations, contrôle des chiffres, Ollama, Steam, barre
  apps.rs, games.rs     applications gourmandes, mode jeu (desktop.rs : fenêtres Windows)
  friends/              messages : chiffrement, conversation, connexion au relais
  launcher.rs           ouverture d'applications, de jeux et de sites
  system/               sysinfo + PDH/DXGI/D3DKMT (win.rs)
  media/                GlobalSystemMediaTransportControls + Core Audio (win.rs)
  secrets.rs, settings.rs, data.rs
```

## Prérequis (une seule fois)

1. **Rust ≥ 1.94.1** : `rustup update stable`
2. **Visual Studio Build Tools** avec la charge « Développement Desktop en C++ » (MSVC + SDK Windows)
3. **Node.js ≥ 20**
4. WebView2 : déjà présent sur Windows 11 (l'installateur le télécharge sinon)

## Lancer et construire

```powershell
cd $HOME\source\Pulse
npm install
npm run app:dev      # mode développement (rechargement à chaud)
npm run app:build    # installateurs dans src-tauri\target\release\bundle\
```

L'installateur se trouve ensuite dans `src-tauri\target\release\bundle\nsis\`.

`npm run dev` seul ouvre l'interface dans un navigateur avec des données **simulées et signalées** (aperçu de développement uniquement, jamais dans l'application).

## Mises à jour automatiques

Les nouveautés de chaque version s'écrivent dans `NOUVEAUTES.md` : Pulse les affiche après la mise à jour et dans Paramètres, et la page de la version les reprend. Un essai refuse une version sans nouveautés.

Pulse se met à jour seul (`tauri-plugin-updater`) :

1. 15 s après le lancement puis toutes les 3 h, l'app lit `https://github.com/hidzaoihgfr/pulse/releases/latest/download/latest.json`.
2. Si une version plus récente existe, elle est téléchargée en arrière-plan et sa **signature est vérifiée** avec la clé publique intégrée à l'app.
3. Installation automatique : immédiate si Pulse est réduit dans la zone de notification (il redémarre réduit), sinon après un compte à rebours d'une minute (bouton « Plus tard » possible). Une version prête est aussi installée à la fermeture.

**Publication** : à chaque envoi sur `main`, le workflow `.github/workflows/release.yml` vérifie si la version de `src-tauri/tauri.conf.json` est nouvelle ; si oui il compile, signe et publie la release GitHub avec `latest.json`. Pour changer de version : `node scripts/version.mjs X.Y.Z`.

**Clé de signature** : un seul secret GitHub, `TAURI_KEY` (44 caractères, une graine Ed25519). Le workflow en dérive la clé complète avec `scripts/signing_key.py` (mot de passe vide). Copie locale hors du dépôt dans `..\Pulse-signature\`. Sans cette graine, impossible de publier une mise à jour acceptée par les Pulse installés : gardez-en une sauvegarde.

## Intégrations

### Shopify
Depuis le 1er janvier 2026, les nouvelles « apps personnalisées » se créent dans le **Dev Dashboard** :
1. Créez une app, scopes `read_orders`, `read_products`, `read_reports`.
2. Pour visiteurs / paniers / conversion (ShopifyQL), demandez l'accès de **niveau 2 aux données clients protégées**.
3. Publiez une version, installez-la sur votre boutique, puis collez Client ID + secret dans Pulse (le jeton de 24 h est renouvelé automatiquement).

Un ancien jeton `shpat_…` reste accepté. Sans ShopifyQL, Pulse calcule CA, commandes, panier moyen, remboursements et meilleurs produits depuis les commandes (60 derniers jours sans `read_all_orders`).
« Paniers abandonnés » est un calcul : sessions avec ajout au panier − sessions avec achat.

### Capteurs du PC
- Sans droits admin : CPU, RAM, disques, réseau, uptime (sysinfo), utilisation GPU et VRAM (compteurs PDH, tous fabricants), température et fréquences GPU (D3DKMT, si le pilote les publie), fréquence CPU effective.

### Applications gourmandes
Top 5 par processeur, mémoire ou carte graphique, regroupé par application (mesuré uniquement quand la page PC est affichée). La croix demande une fermeture normale ; l'arrêt forcé n'est proposé que si l'application tourne encore. Windows et Pulse ne peuvent pas être fermés d'ici.

### Jarvis (assistant)
**Alt + J** ouvre une barre au-dessus des autres fenêtres, même quand Pulse est caché.
- **Principe** : Pulse calcule, l'IA rédige. L'IA locale ([Ollama](https://ollama.com), `qwen3:8b` conseillé pour 8 Go de mémoire vidéo) choisit une consultation, reçoit des chiffres déjà mis en forme, puis chaque nombre de sa réponse est comparé aux données. En cas d'écart répété, Pulse répond lui-même.
- **Façon de parler** : une phrase, deux au plus (trois pour un résumé), dans des mots de tous les jours et en vouvoyant. Le reste est derrière « Détails ». Pulse raccourcit et corrige lui-même le tutoiement ; un essai avec une vraie IA est prévu (`PULSE_TEST_OLLAMA=qwen3:8b cargo test speaks_naturally -- --nocapture`).
- **Sans IA** (partie en cours, Ollama fermé) : les questions courantes sont comprises par des règles simples.
- **Pendant une partie** : le modèle est déchargé de la carte graphique. Les notes de mise à jour officielles viennent de l'interface publique de Steam ; seul le nom du jeu est envoyé.
- **Rien n'est conservé** : la conversation reste en mémoire et s'efface après 10 minutes.
- **Claude en renfort** (désactivé par défaut) : `claude-opus-5-6` via le SDK Rust officiel, avec votre clé rangée dans le Gestionnaire d'identification Windows. Rien ne part sans accord : la barre montre le texte exact, dont chaque ligne peut être retirée, et redemande l'accord si Claude veut une donnée de plus. Recherche internet au choix. Plafond mensuel (5 $ par défaut). Anthropic conserve les échanges 30 jours ; si Opus décline à tort une question, un autre modèle Claude peut prendre le relais.
- **Voix** : maintenir le raccourci pour parler, relâcher pour envoyer (appui court : ouvrir la barre). La reconnaissance (NVIDIA Parakeet v3, CC-BY 4.0) tourne sur le processeur avec [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) : le son du micro reste en mémoire et n'est jamais envoyé ni enregistré. Un seul téléchargement (488 Mo), vérifié par empreinte.
- **Voix de Jarvis** : [ElevenLabs](https://elevenlabs.io) uniquement, avec la clé de l'utilisateur (coffre-fort de Windows) et la voix choisie par son identifiant, essayée avant d'être gardée. `eleven_v4` par défaut, `eleven_flash_v2_5` au choix. Le texte lu, montants compris, part chez ElevenLabs. Sans clé ou sans internet, Jarvis répond par écrit.
- **Expressions** : avec `eleven_v4`, des règles (`voice/tone.rs`) ajoutent respirations, pauses et ton selon le propos. Le texte affiché et les mots prononcés ne changent pas ; rien n'est envoyé aux modèles qui liraient ces indications.
- **« OK Jarvis »** (désactivé par défaut) : un détecteur de parole (Silero VAD, MIT) surveille le micro ; le début de chaque phrase passe par la reconnaissance française locale, et tout ce qui ne contient pas « OK Jarvis » est oublié. Environ 800 Mo de mémoire vive, rien sur la carte graphique ni sur le disque (`src-tauri/src/jarvis/voice/wake.rs`).
- **Appel** : une conversation continue, du bouton téléphone de la barre (ou « on s'appelle ») jusqu'à « raccroche », « au revoir » ou le bouton rouge. Tout est écouté sur ce PC. On peut lui couper la parole : son propre texte étant connu, ce que le micro capte de sa voix dans les haut-parleurs est écarté. Une phrase coupée par une hésitation est recollée. La barre se range en pastille déplaçable ; en partie, rien ne s'affiche, sauf s'il faut un clic. Ce qu'il ne comprend pas n'est signalé qu'une fois : on parle peut-être à quelqu'un d'autre. Chaque réponse lue consomme des crédits ElevenLabs (`src-tauri/src/jarvis/voice/call.rs`).
- **Actions** : ajouter, modifier ou supprimer une transaction ou un événement, fixer un budget, changer un réglage, piloter la musique. L'ordre est compris par des règles (`command.rs`), ou par l'IA locale qui ne fait que recopier des morceaux de phrase. Une fiche montre ce qui va changer ; rien n'est écrit avant validation, une suppression exige un clic, et la dernière action s'annule (`actions.rs`). Aucune IA ne peut valider ni exécuter. Google Agenda reste en lecture seule.
- **Avec ses propres mots** : des familles de mots sont reconnues sans IA (« éteins », « coupe », « stoppe »…). Si la phrase reste inconnue, l'IA locale choisit une intention dans une liste fermée ; Pulse vérifie et agit.
- **Applications, jeux et sites** : menu Démarrer, bibliothèques Steam, sites connus ou ajoutés dans les réglages, sinon une recherche. Navigateur au choix. Seuls des éléments trouvés sur le PC sont lancés, jamais une commande dictée.
- **Accord vocal exclu** : un envoi à Claude demande toujours un clic.

### Messages entre deux Pulse
Deux personnes, chacune son PC : on laisse un message, l'autre le voit en haut de son Pulse, tout de suite ou à la prochaine ouverture. Désactivé tant qu'un nom n'est pas choisi dans la page Messages.
- **Relier** : l'un crée un code de 80 bits (24 h, une seule fois), l'autre le tape, le premier confirme. Un Pulse n'est relié qu'à un seul autre. Les clés publiques s'échangent chiffrées avec ce code ; le relais n'en voit que l'empreinte.
- **Notification** : « Vous avez reçu un message » reste en haut jusqu'à la lecture. Si Pulse n'est pas devant, Windows prévient ; pendant une partie, rien, puis un résumé.
- **Chiffrement** : de bout en bout (X25519, XChaCha20-Poly1305), sans confidentialité persistante : une clé volée permettrait de relire les anciens messages interceptés. Clés privées dans le coffre-fort de Windows. Gardés 30 jours au plus par le relais pour un absent, effacés dès réception.
- **Ce que voit le relais** : des identifiants aléatoires, qui écrit à qui, quand, et la taille. Ni nom, ni texte.
- **Jarvis** : « laisse-lui un message : bonne nuit », « envoie à Sam : j'arrive » (avec validation), « j'ai des messages ? ». Le texte reçu n'est jamais donné à une IA ; il n'est lu à voix haute, donc envoyé à ElevenLabs, que si l'option est activée.

**Relais** (`serveur/`) : Cloudflare Workers et un Durable Object SQLite. `npm run essai` le teste sur le moteur de Cloudflare, en local (ou celui en ligne : `npm run essai -- pulse-relais.pulse-amis.workers.dev`) ; `npm run publier` le met en ligne. Son adresse est dans `src-tauri/src/friends/link.rs`.

### Mode jeu
Un jeu est reconnu après 10 s en plein écran s'il vient d'une bibliothèque connue (Steam, Epic, Xbox…) ou s'il utilise au moins 15 % de la carte graphique ; navigateurs et lecteurs vidéo sont exclus. Les parties de plus de 2 minutes sont enregistrées avec durée, usage moyen et température maximale de la carte graphique. Les mises à jour automatiques attendent la fin de la partie. Un jeu en mode fenêtré n'est pas détecté.

### Légèreté
- **Pas vu, pas dessiné** : recouvert en entier (jeu en plein écran, fenêtre agrandie), réduit ou rangé près de l'horloge, Pulse ne dessine plus rien et espace ses mesures. Il reprend dès qu'on le voit, sans trou dans les courbes.
- **Mouvements lents** (fond, courbes) : avancés par petits pas invisibles à l'œil, au lieu d'une image par rafraîchissement de l'écran.
- **Pendant une partie** : priorité réduite sur le processeur. L'IA locale rend la carte graphique, y compris pour un jeu en fenêtre venu d'une bibliothèque connue.
- **Mesurer** : `.github/essai/mesure.mjs` compare le coût de Pulse au repos et derrière un faux jeu, sur un vrai Windows.

### Média
API `GlobalSystemMediaTransportControlsSessionManager` (celle du panneau multimédia de Windows) : titre, artiste, pochette, progression, lecture/pause/suivant/précédent/position. Volume et sourdine par application via le mélangeur Core Audio (repli sur le volume système si l'application n'est pas trouvée).

### Banque / Google Agenda
Import CSV des relevés (formats français, déduplication) et saisie manuelle disponibles. Connexion bancaire directe et synchronisation Google Agenda : architecture prête, intégration à venir (signalé dans l'interface).

## Données et confidentialité
Tout reste local. Paramètres → Données : export/restauration JSON (sans les secrets), effacement sélectif.

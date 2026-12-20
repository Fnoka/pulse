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
  pages/                Home, Business, Finances, Agenda, PC, Media, Settings
  components/           verre, graphiques, contrôles, lecteur
  lib/                  IPC, état global, formats, catalogues, démo (signalée)
src-tauri/src/
  lib.rs                démarrage, zone de notification, fenêtre, commandes
  db.rs                 SQLite + migrations
  finance.rs            transactions, budgets, synthèses, import CSV
  agenda.rs             événements + boucle de rappels (notifications natives)
  shopify.rs            client credentials / jeton, GraphQL Admin, ShopifyQL, repli commandes
  system/               sysinfo + PDH/DXGI/D3DKMT (win.rs) + LibreHardwareMonitor WMI (lhm.rs)
  media/                GlobalSystemMediaTransportControls + Core Audio (win.rs)
  secrets.rs, settings.rs, data.rs
```

## Prérequis (une seule fois)

1. **Rust ≥ 1.92** : `rustup update stable`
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

Pulse se met à jour seul (`tauri-plugin-updater`) :

1. 15 s après le lancement puis toutes les 3 h, l'app lit `https://github.com/Fnoka/pulse/releases/latest/download/latest.json`.
2. Si une version plus récente existe, elle est téléchargée en arrière-plan et sa **signature est vérifiée** avec la clé publique intégrée à l'app.
3. Installation automatique : immédiate si Pulse est réduit dans la zone de notification (il redémarre réduit), sinon après un compte à rebours d'une minute (bouton « Plus tard » possible). Une version prête est aussi installée à la fermeture.

**Publication** : à chaque envoi sur `main`, le workflow `.github/workflows/release.yml` vérifie si la version de `src-tauri/tauri.conf.json` est nouvelle ; si oui il compile, signe et publie la release GitHub avec `latest.json`. Pour changer de version : `node scripts/version.mjs X.Y.Z`.

**Clé de signature** : stockée hors du dépôt dans `..\Pulse-signature\` (fichiers `SECRET-1/2/3-…txt`) et dans les secrets GitHub `TAURI_KEY_PART1` + `TAURI_KEY_PART2` (clé coupée en deux, limite de taille de l'interface GitHub) et `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Sans elle, impossible de publier une mise à jour acceptée par les Pulse installés : gardez une copie de `sauvegarde\cle-privee-complete.txt`.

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
- **Températures CPU / disques** : lancez [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases) en administrateur avec le pilote **PawnIO** ; Pulse lit ses capteurs via WMI. Sans lui : « indisponible », jamais une valeur inventée.

### Média
API `GlobalSystemMediaTransportControlsSessionManager` (celle du panneau multimédia de Windows) : titre, artiste, pochette, progression, lecture/pause/suivant/précédent/position. Volume et sourdine par application via le mélangeur Core Audio (repli sur le volume système si l'application n'est pas trouvée).

### Banque / Google Agenda
Import CSV des relevés (formats français, déduplication) et saisie manuelle disponibles. Connexion bancaire directe et synchronisation Google Agenda : architecture prête, intégration à venir (signalé dans l'interface).

## Données et confidentialité
Tout reste local. Paramètres → Données : export/restauration JSON (sans les secrets), effacement sélectif.

# Contribuer à heartai

Merci de votre intérêt. Les rapports de bug, les idées, les corrections et les nouvelles émotions sont bienvenus.

## Signaler un bug ou proposer une idée

Ouvrez une issue. Pour un bug, indiquez :

- votre système et le résultat de `heartai --version` ;
- la commande, l'appel MCP ou la requête HTTP en cause ;
- le résultat attendu et le résultat obtenu.

Ne joignez pas la sortie de `heartai export` ni votre fichier de base sans les relire : ils contiennent le texte des souvenirs et des événements.

Pour un changement important, ouvrez une issue avant d'écrire le code. C'est nécessaire pour toute modification d'une formule, du schéma SQL, d'un outil MCP ou d'une route HTTP, qui sont fixés par le [cahier des charges](docs/cahier-des-charges.md).

## Préparer son poste

Il faut Rust stable, 1.98 au minimum, et un compilateur C pour SQLite, qui est compilé avec le projet.

```sh
cargo build
cargo test --workspace
```

## Avant d'ouvrir une pull request

Ces trois commandes doivent réussir. L'intégration continue les relance sous Linux, macOS et Windows.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Si le changement touche au calcul ou au stockage, mesurez aussi la vitesse :

```sh
cargo test --release -p heart-engine --test engine -- --ignored --nocapture
```

Gardez une pull request par sujet, avec un test pour chaque comportement ajouté ou corrigé.

## Règles du code

- **Calcul pur :** `heart-core` n'accède ni au disque, ni au réseau, ni à l'horloge. L'heure et l'état sont des paramètres. La graine du hasard aussi.
- **Déterminisme :** le même journal doit toujours donner le même état. Utilisez `libm` pour les fonctions mathématiques, et parcourez les sommes dans l'ordre alphabétique des clés.
- **Hasard :** tout tirage passe par `Seed`, dans `heart-core`, pour rester rejouable. La graine d'un cœur n'apparaît jamais dans une réponse, un export ou un journal technique.
- **Aucune émotion en dur :** toutes passent par le format de plugin, y compris celles de départ.
- **Sûreté :** pas de `unsafe`, et pas de `unwrap` hors des tests.
- **Confidentialité :** aucun texte d'événement, de question ou de souvenir dans les journaux techniques ou les erreurs internes. En mode `serve`, `stdout` est réservé à MCP.
- **Migrations :** ne modifiez jamais un fichier déjà publié dans `crates/heart-store/migrations/`. Ajoutez le numéro suivant et déclarez-le dans `sqlite.rs`.
- **Langue :** identifiants en anglais ; commentaires, messages et documentation en français.

La documentation et le skill ne doivent jamais affirmer que l'IA ressent réellement des émotions : elles sont simulées.

## Proposer une émotion

1. Créez un dossier dans `examples/emotions/` avec un fichier `emotion.toml`. Partez de `sadness`, ou de `trust` si un composant WebAssembly est vraiment nécessaire.
2. Essayez-la avec `heartai plugin add DOSSIER`, puis `heartai heart show ID`.
3. Expliquez dans la pull request ce qu'elle apporte et comment vous avez choisi ses coefficients.

Toute modification d'une émotion publiée demande un nouveau numéro de `version`. Les émotions de `emotions/` ne sont installées qu'à la création d'une base : les bases existantes gardent leur version tant que `plugin add` n'est pas lancé.

Pour un composant WebAssembly, joignez le code source et le fichier `emotion.wasm` recompilé avec les commandes du [README](README.md#ajouter-une-émotion).

## Publier une version

Tous les crates partagent le numéro `version` de `[workspace.package]`, dans `Cargo.toml`. Décrivez chaque changement visible dans la partie « Non publié » de [CHANGELOG.md](CHANGELOG.md). Pour publier :

1. Changez `version` dans `Cargo.toml`, puis lancez `cargo build` pour mettre à jour `Cargo.lock`.
2. Dans `CHANGELOG.md`, déplacez « Non publié » sous le nouveau numéro, avec la date, et mettez à jour les liens du bas.
3. Poussez le commit sur `main` et attendez que l'intégration continue réussisse.
4. Créez et poussez le tag : `git tag -a v0.2.0 -m "heartai v0.2.0"`, puis `git push origin v0.2.0`.

Le tag lance `.github/workflows/release.yml`, qui compile les binaires et publie la release avec les notes du journal. Il échoue si le tag et `Cargo.toml` diffèrent. Les binaires macOS sont ajoutés après coup : si leur job échoue faute de machine, relancez-le.

## Licence des contributions

En proposant une contribution, vous acceptez qu'elle soit distribuée sous la [licence MIT](LICENSE) du projet.

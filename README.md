<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo/heartai-logo-dark.svg">
    <img src="docs/images/logo/heartai-logo-light.svg" alt="heartai" width="420">
  </picture>
</h1>

heartai donne à un modèle d'IA une personnalité stable et des émotions **simulées** qui influencent ses choix. C'est un moteur local en Rust, relié au modèle par un serveur MCP et un skill. Il fonctionne aussi seul, dans un jeu ou une application. Le modèle n'éprouve rien : le moteur calcule des nombres, de façon rejouable et explicable.

Le cahier des charges est dans [docs/cahier-des-charges.md](docs/cahier-des-charges.md).

## Démarrer

Télécharger l'archive de son système dans la [dernière release](https://github.com/fabricelifaa/heartai/releases/latest) et placer `heartai` dans le `PATH`, ou compiler depuis les sources :

```sh
cargo install --path crates/heart-cli
```

Créer ensuite des cœurs, depuis le dossier du projet ou de l'archive :

```sh
heartai heart create rex  --name Rex  --profile examples/profiles/game-character.toml
heartai heart create alba --name Alba --profile examples/profiles/companion.toml
heartai heart show rex
```

Déclarer ensuite le serveur dans le client MCP :

```json
{
  "mcpServers": {
    "heartai": {
      "command": "heartai",
      "args": ["serve"],
      "env": { "HEARTAI_HEART": "rex" }
    }
  }
}
```

Avec Claude Code : `claude mcp add heartai --env HEARTAI_HEART=rex -- heartai serve`.

Le skill à donner au modèle est dans `skills/heartai/`. Pour Claude Code, copier ce dossier dans `~/.claude/skills/`.

## Sans modèle d'IA

Le cœur ressent, choisit et se souvient aussi pour un jeu ou une application, sans modèle ni MCP. L'API HTTP écoute uniquement sur `127.0.0.1` :

```sh
HEARTAI_HTTP_TOKEN=un-jeton-assez-long heartai serve --http 127.0.0.1:7878

curl -H "Authorization: Bearer un-jeton-assez-long" -H "Content-Type: application/json" \
  -d '{"idempotency_key": "tour-1", "event": "discovery"}' \
  http://127.0.0.1:7878/v1/hearts/rex/feel
```

Sans `HEARTAI_HTTP_TOKEN`, un jeton est créé à chaque lancement et affiché sur la sortie d'erreur.

`--http` ajoute l'API au serveur MCP, dans le même processus : un modèle et un jeu peuvent partager le même cœur. Pour cela, ajouter `"--http", "127.0.0.1:7878"` aux `args` du client MCP et `HEARTAI_HTTP_TOKEN` à son `env`. Quand ce client se déconnecte, tout s'arrête. Sans client MCP, l'API fonctionne seule. Un port ne sert qu'à un processus : si le client MCP ouvre plusieurs sessions à la fois, lancer plutôt l'API à part, sur la même base.

| Route | Corps ou paramètres |
| --- | --- |
| `POST /v1/hearts/{id}/feel` | `idempotency_key`, puis `event` (un mot du catalogue) ou `appraisal` avec `summary` ; `remember` facultatif |
| `POST /v1/hearts/{id}/decide` | `idempotency_key`, `question`, `options` (chacune avec `action`, un mot du catalogue, ou `id` et `features`) ; `stakes` facultatif |
| `GET /v1/hearts/{id}/state` | |
| `GET /v1/hearts/{id}/memories` | `query` et `limit`, facultatifs |
| `POST /v1/hearts/{id}/impulse` | Prend l'envie du moment. Réponse `{"impulse": null}` s'il n'y en a pas |

Les mots viennent de [catalog/default.toml](catalog/default.toml). `--catalog FICHIER` le remplace par celui de l'application. Une page web n'a accès à l'API que si son adresse est donnée avec `--allow-origin`.

Un programme Rust peut utiliser directement le crate `heart-engine`, dont la documentation contient un exemple.

## Réglages d'un cœur

Le fichier de profil contient les cinq traits et deux réglages facultatifs :

- `unpredictability`, de 0 (par défaut) à 1 : dose la surprise. Le choix est tiré au sort, et les options préférées ont plus de chances de sortir. Un choix marqué `stakes: "high"` n'est jamais tiré au sort. La même question, reposée dans les 10 minutes sans nouvel événement, rend le même choix.
- `impulses`, `false` par défaut : autorise les envies, comme celle du plugin `examples/emotions/boredom` quand l'ennui monte.

Le hasard se rejoue : `heartai replay` retrouve chaque tirage.

## Commandes

```text
heartai serve [--http 127.0.0.1:7878 [--catalog FICHIER] [--allow-origin ORIGINE]]
heartai heart create ID --name NOM --profile profil.toml
heartai heart list | show ID | set-profile ID profil.toml | delete ID
heartai plugin add DOSSIER | list | disable ID | enable ID
heartai memory list ID | delete ID NUMERO
heartai export ID        # état, journal et souvenirs en JSON
heartai replay ID        # recalcule l'état et signale tout écart (code de sortie 1)
```

La base est choisie par `--db CHEMIN`, sinon par `HEARTAI_DB`, sinon dans le dossier de données de l'utilisateur (`%LOCALAPPDATA%\heartai` sous Windows, `~/.local/share/heartai` sous Linux, `~/Library/Application Support/heartai` sous macOS). Elle ne doit pas être sur un disque réseau.

`heart delete` et `memory delete` sont immédiats et définitifs. Un événement trop faible pour devenir un souvenir garde son résumé dans le journal : seul `heart delete` l'efface.

## Ajouter une émotion

Un plugin est un dossier contenant `emotion.toml`. Il se branche pendant que le serveur tourne :

```sh
heartai plugin add examples/emotions/sadness
```

Pour une logique que les formules ne permettent pas, `emotion.toml` peut citer un composant WebAssembly qui suit [wit/emotion.wit](wit/emotion.wit). `examples/emotions/trust` en est un exemple complet. Pour le recompiler :

```sh
rustup target add wasm32-unknown-unknown
cd examples/emotions/trust
cargo build --release --target wasm32-unknown-unknown
cd ../../..
cargo run -p heart-plugins --example componentize -- \
  examples/emotions/trust/target/wasm32-unknown-unknown/release/trust.wasm \
  examples/emotions/trust/emotion.wasm
```

`componentize` fait la même chose que `wasm-tools component new`. Le composant n'a accès à rien et ses ressources sont limitées. S'il échoue, son effet est nul et la réponse contient un avertissement.

Une version publiée ne change jamais : modifier un plugin demande un nouveau numéro de version.

## Organisation

| Crate | Rôle |
| --- | --- |
| `heart-core` | Calcul pur : émotions, oubli, décision, tirage, envies. Ni disque, ni réseau, ni horloge |
| `heart-store` | Trait `Store` et backend SQLite |
| `heart-plugins` | Lecture et vérification des plugins, isolation WebAssembly |
| `heart-engine` | Point d'entrée unique, qui relie calcul, plugins et stockage. Utilisable comme bibliothèque |
| `heart-mcp` | Serveur MCP et ses quatre outils |
| `heart-http` | API HTTP locale |
| `heart-cli` | Binaire `heartai` |

Les cinq émotions de départ sont dans `emotions/`, au même format que les autres.

## Vérifier

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test --release -p heart-engine --test engine -- --ignored --nocapture   # vitesse
```

## Versions

Les numéros suivent [SemVer](https://semver.org/lang/fr/). Les changements de chaque version sont dans [CHANGELOG.md](CHANGELOG.md).

## Contribuer

Voir [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

heartai est un logiciel libre, distribué sous [licence MIT](LICENSE).

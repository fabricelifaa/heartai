# heartai

heartai donne à un modèle d'IA une personnalité stable et des émotions **simulées** qui influencent ses choix. C'est un moteur local en Rust, relié au modèle par un serveur MCP et un skill. Le modèle n'éprouve rien : le moteur calcule des nombres, de façon déterministe et explicable.

Le cahier des charges est dans [Cahier des charges technique le cœur IA.md](<Cahier des charges technique le cœur IA.md>).

## Démarrer

```sh
cargo install --path crates/heart-cli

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

## Commandes

```text
heartai serve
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
| `heart-core` | Calcul pur : émotions, oubli, décision. Ni disque, ni réseau, ni horloge |
| `heart-store` | Trait `Store` et backend SQLite |
| `heart-plugins` | Chargement des plugins, isolation WebAssembly, et `Engine`, qui relie calcul et stockage |
| `heart-mcp` | Serveur MCP et ses quatre outils |
| `heart-cli` | Binaire `heartai` |

Les cinq émotions de départ sont dans `emotions/`, au même format que les autres.

## Vérifier

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test --release -p heart-plugins --test engine -- --ignored --nocapture   # vitesse
```

## Contribuer

Voir [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

heartai est un logiciel libre, distribué sous [licence MIT](LICENSE).

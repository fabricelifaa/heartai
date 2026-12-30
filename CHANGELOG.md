# Journal des versions

Toutes les évolutions notables de heartai sont décrites ici. Le format suit [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/) et les numéros suivent [SemVer](https://semver.org/lang/fr/). Tant que la version est en `0.x`, une version mineure peut contenir un changement incompatible.

## [Non publié]

## [0.1.0] - 2026-12-30

Première version publiée.

### Ajouté

- Moteur local d'émotions **simulées** : personnalité en cinq traits, oubli, souvenirs et décisions, avec un calcul rejouable et explicable.
- Cinq émotions de départ : joie, peur, colère, curiosité et égoïsme.
- Plugins d'émotion en TOML, ou en WebAssembly isolé pour les cas complexes, à brancher pendant que le serveur tourne. Exemples : `sadness`, `boredom` et `trust`.
- Serveur MCP et skill pour relier un modèle d'IA.
- API HTTP locale, protégée par un jeton, pour les jeux et les applications sans modèle.
- Imprévisibilité réglable et envies spontanées, par cœur.
- Commandes `heartai` : gestion des cœurs, des plugins et des souvenirs, `export` et `replay`.
- Logo du projet, dans `docs/images/logo/`.

[Non publié]: https://github.com/fabricelifaa/heartai/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/fabricelifaa/heartai/releases/tag/v0.1.0

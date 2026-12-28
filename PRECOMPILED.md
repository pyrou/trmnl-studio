# Préparer une image précompilée

Le workflow manuel [Build TRMNL Studio image](.github/workflows/trmnl-studio-image.yml)
construit deux images sur des runners natifs : `aarch64` pour le Raspberry Pi 5
en 64 bits, et `amd64`. Par défaut, `publish` vaut `false` : l'exécution vérifie
les constructions sans envoyer d'image à un registre. Avec `publish: true`,
le workflow pousse les images et un manifeste multiarchitecture versionné sur
GHCR, puis les signe. Aucune publication n'est déclenchée automatiquement.

La version du tag est lue dans `config.yaml`. Le workflow refuse les versions
qui ne sont pas au format `x.y.z` et n'écrase pas une image portant déjà ce tag.
Pour reprendre une publication partielle, utiliser exactement le même commit ;
pour un code différent, utiliser une nouvelle version. Le workflow requiert les
permissions GitHub Actions `packages: write` et `id-token: write` uniquement
pour publier et signer. GitHub doit proposer le runner ARM64 au dépôt concerné.

## Publication et installation

L'application déclare `image: ghcr.io/pyrou/trmnl-studio` dans `config.yaml`.
Home Assistant télécharge le tag correspondant à `version` au lieu de compiler
sur la machine. Le manifeste doit être accessible sans authentification et
contenir les deux architectures avant de proposer une nouvelle version.

Pour publier une nouvelle version, préparer le changement sur une branche,
lancer le workflow avec `publish: true`, puis vérifier le manifeste et son accès
anonyme avant de rendre cette version disponible sur la branche principale.

## Autres architectures et compilation locale

Les architectures déclarées par l'application sont `aarch64` et `amd64` ; le
manifeste précompilé prévu couvre les deux. Home Assistant ne sélectionne pas
automatiquement une compilation locale si un manifeste manque pour une autre
architecture. Pour construire localement, conserver une variante du manifeste
**sans `image`** et son `Dockerfile`, et ne déclarer une architecture qu'après
avoir vérifié qu'elle fonctionne. Ne pas ajouter d'architecture non testée au
manifeste de l'application.

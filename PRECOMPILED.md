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

## Avant d'activer le téléchargement dans Home Assistant

1. Construire et vérifier les deux architectures depuis le commit de la version.
2. Publier explicitement l'image sur un registre joignable par Home Assistant.
   Avec ce dépôt, le nom prévu est `ghcr.io/pyrou/trmnl-studio:<version>`.
   Les paquets GHCR sont privés par défaut : vérifier les droits d'accès du
   superviseur. Ne pas changer leur visibilité sans décision explicite.
3. Vérifier le manifeste et les deux architectures disponibles. Ensuite seulement,
   ajouter au manifeste de l'application, avec la même version :

   ```yaml
   image: ghcr.io/pyrou/trmnl-studio
   ```

   Le superviseur choisira l'architecture dans le manifeste et tirera le tag
   correspondant à `version`. Une version ne doit être proposée dans le magasin
   qu'après la disponibilité de son image, pour éviter une mise à jour cassée.

`config.yaml` ne contient volontairement pas encore `image` : aucune image n'a
été publiée ni rendue accessible. L'installation actuelle reste donc construite
à partir du `Dockerfile` local.

## Autres architectures et compilation locale

Les architectures déclarées par l'application sont `aarch64` et `amd64` ; le
manifeste précompilé prévu couvre les deux. Home Assistant ne sélectionne pas
automatiquement une compilation locale si un manifeste manque pour une autre
architecture. Pour construire localement, conserver une variante du manifeste
**sans `image`** et son `Dockerfile`, et ne déclarer une architecture qu'après
avoir vérifié qu'elle fonctionne. Ne pas ajouter d'architecture non testée au
manifeste de l'application.

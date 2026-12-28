# TRMNL Studio

TRMNL Studio regroupe le serveur BYOS, la playlist et les écrans Rhai. Il est
fourni avec trois modèles : calendrier, énergie et météo. Chaque modèle peut être
modifié dans l'application ; aucun fichier YAML d'écran n'est nécessaire.

## Configuration

Dans les options de l'application Home Assistant :

- `base_url` : adresse HTTP de ce serveur accessible **depuis le TRMNL**, par
  exemple `http://192.0.2.10:8105` en adaptant l'adresse. Ne pas utiliser
  `localhost` sauf si le TRMNL est sur la même machine.
- `refresh_minutes` (**Default refresh rate**) : délai par défaut entre deux demandes d'actualisation, de 5 à 1440 minutes. Chaque écran peut définir sa propre durée dans son éditeur ; laisser le champ vide pour utiliser ce délai par défaut.

Démarrer l'application et ouvrir **Interface Web** depuis Home Assistant.
L'interface passe par Ingress ; le port 8105 sert au protocole du TRMNL.
Les écrans, ressources et le jeton d'appairage sont conservés dans le stockage
persistant de l'application. Inclure les données de l'application dans les
sauvegardes Home Assistant.

## Écrans et playlist

La liste des écrans est la playlist. Cocher un écran pour l'activer ; utiliser
les flèches pour changer l'ordre. Seuls les écrans actifs tournent, dans l'ordre
indiqué. Le badge **Actuellement affiché** indique le dernier écran sélectionné
pour un TRMNL lors d'une demande de rotation. Il est optimiste : un échec de
téléchargement ou d'affichage peut laisser un autre écran sur l'appareil. Il est
réinitialisé au redémarrage de Studio et correspond à la dernière demande reçue
si plusieurs appareils utilisent le serveur. Un nouvel écran est créé désactivé : ouvrir **Modifier**, saisir son
nom et son script, choisir **Aperçu**, puis **Enregistrer** et l'activer. L'aperçu
utilise le contenu courant de l'éditeur, même s'il n'est pas enregistré. Les
messages d'erreur indiquent une erreur de script ou d'accès aux données.

Les journaux de l'application Home Assistant indiquent les requêtes BYOS, leur
statut, l'écran sélectionné et les métadonnées utiles du TRMNL (dont la version
du firmware et la source de mise à jour lorsqu'elles sont fournies). Les jetons,
les paramètres d'URL et le contenu des journaux envoyés par l'appareil ne sont
pas enregistrés. Pour diagnostiquer une navigation, consulter ces journaux juste
après l'appui ; une image demandée avec succès ne confirme pas son affichage.

Les modèles contiennent leurs paramètres dans les fonctions `config_…` en tête
du script. Dans le calendrier, adapter la liste des entités dans
`config_calendars()` et ajouter les calendriers voulus, y compris celui des
jours fériés s'il existe comme entité Home Assistant.
Dans la météo, adapter `config_entity()` et `config_location()`. Ajuster
`config_timezone()` si nécessaire. L'écran énergie utilise les sources du
tableau de bord Énergie de Home Assistant ; les montants sont affichés en euros.
Les données manquantes sont représentées par `—`. Les événements présents dans
plusieurs calendriers apparaissent plusieurs fois.

## Images et polices

Dans **Ressources**, importer un PNG transparent ou une police `.ttf` / `.otf`
(8 Mo maximum par fichier). Les noms autorisent les lettres et chiffres ASCII,
le point, le tiret et le soulignement. Un nom déjà présent ne peut pas être
écrasé : supprimer l'ancien fichier avant d'en importer un nouveau sous le même
nom. La suppression est définitive et peut casser les écrans qui l'utilisent.

```rhai
draw_image("assets/sunny.png", 50, 50, 120, 120);
let face = font("assets/ma-police.ttf", 32);
let taille = draw_text("Bonjour", face, 50, 200, 0, 400);
```

Le style est facultatif : sans troisième argument, `font` utilise `regular`.
Pour une police importée, le fichier détermine le style ; utilisez par exemple
le fichier gras correspondant si nécessaire. Pour `sans`, indiquez `"bold"`
en troisième argument pour utiliser la variante grasse.

Un script peut aussi lire l'état et les attributs d'une entité Home Assistant :

```rhai
let capteur = ha_state("sensor.temperature_salon");
draw_text(capteur.state, font("sans", 32, "regular"), 50, 250, 0, 400);
```

`draw_text(texte, police, x, y, gris, largeur)` dessine le texte avec retour
à la ligne à la largeur maximale indiquée, puis retourne une map contenant
`width` et `height` en pixels. La largeur est facultative : sans elle, le texte
est dessiné sans limitation de largeur. Le niveau de gris va de 0 (noir) à 255
(blanc). Les dimensions décrivent le texte mis en page, même si une partie est
hors de l'écran.

Pour connaître les dimensions avant de choisir la position, `measure_text`
reste disponible. La signature existante `draw_text(layout, x, y, gris)` reste
compatible :

```rhai
let layout = measure_text("Bonjour", face, 400);
draw_text(layout, 936 - layout.width / 2, 200, 0);
```

Les modèles sont copiés à la première initialisation : les scripts déjà
personnalisés dans Studio restent inchangés lors d'une mise à jour.

L'état Home Assistant est une chaîne, y compris pour un capteur numérique ;
les attributs sont accessibles via `capteur.attributes`. Une entité introuvable
provoque une erreur affichée dans l'aperçu.

Le moteur fournit les fonctions utilisées par les trois modèles ; il ne constitue
pas encore un système de layout général.

## TRMNL

Lorsque les aperçus sont corrects, le TRMNL peut être configuré pour utiliser
l'adresse BYOS de cette application. **Changer le serveur BYOS remplace la
playlist cloud actuelle** : les écrans cloud n'apparaîtront plus tant qu'ils ne
seront pas recréés localement. Les aperçus et les images du serveur BYOS sont
accessibles sur le réseau local et peuvent contenir des données privées ; utiliser
un réseau de confiance. Certaines sources Home Assistant peuvent nécessiter
Internet. Si aucun écran n'est actif, la demande de rotation échoue.

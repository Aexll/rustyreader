# FastRead RSVP — script Tampermonkey

Lit n'importe quel texte sélectionné sur une page web en mode RSVP :
les mots défilent un par un au centre de l'écran, une lettre en rouge.

## Installation

1. Installer l'extension [Tampermonkey](https://www.tampermonkey.net/).
2. Tableau de bord Tampermonkey › *Utilitaires* › *Importer depuis un fichier*
   et choisir `fastread-rsvp.user.js`
   (ou créer un nouveau script et y coller le contenu du fichier).

## Utilisation

Sélectionner du texte, puis au choix :

- cliquer sur le bouton **▶ Lire** qui apparaît près de la sélection ;
- appuyer sur **Alt+R** ;
- menu Tampermonkey › *Lire la sélection ou le presse-papiers (RSVP)*.

### Google Docs, PDF et autres textes non sélectionnables

Certaines pages ne laissent pas le script voir la sélection : Google Docs
dessine son texte lui-même, et les lecteurs PDF des navigateurs n'acceptent
aucun script. Dans ce cas, **copier le texte (Ctrl+C) puis appuyer sur Alt+R** :
sans sélection visible, le script lit le presse-papiers (le navigateur demande
l'autorisation la première fois). Les mots coupés en fin de ligne par un PDF
(« lec- / ture ») sont recollés.

Depuis le lecteur PDF du navigateur, où le script ne tourne pas, copier le
texte puis faire Alt+R dans un autre onglet.

| Touche | Action |
|---|---|
| Espace / clic | Lecture / pause |
| ↑ ↓ | Vitesse ±25 mots/min (Maj : ±100) |
| ← → | Mot précédent / suivant (Maj : 10 mots) |
| Ctrl+← → | Phrase précédente / suivante |
| + − | Taille du texte |
| Échap | Fermer |

La vitesse et la taille sont mémorisées. Les pauses sont plus longues sur la
ponctuation et les mots longs.

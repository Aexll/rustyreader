# FastRead

Lecture rapide mot à mot (méthode RSVP) : les mots défilent au centre de l'écran,
une lettre de fixation en rouge, avec détection des dialogues (couleur et nom du
personnage qui parle). Mode sombre, polices lisibles au choix : Atkinson Hyperlegible,
Lexend, Andika et OpenDyslexic (pour les dyslexiques), touche **P** ou *Réglages*.

Formats : PDF (avec texte, pas les scans) et TXT.

## Lancer

```sh
cargo run --release              # reprend le dernier livre
cargo run --release -- livre.pdf
```

## Raccourcis

| Touche | Action |
|---|---|
| Espace / clic | Lecture / pause |
| ↑ ↓ | Vitesse ±25 mots/min (Maj : ±100) |
| ← → | Mot précédent / suivant (Maj : 10 mots) |
| Ctrl/Cmd + ← → | Phrase précédente / suivante |
| Page↑ Page↓ | Paragraphe précédent / suivant |
| Début / Fin | Début du chapitre / chapitre suivant |
| C | Chapitres |
| + − | Taille du texte |
| F / F11 | Plein écran |
| P | Changer de police |
| H | Aide |

### Raccourci global : lire depuis n'importe quelle application

Sélectionnez du texte dans n'importe quelle application (navigateur, Word,
Google Docs, lecteur PDF…) puis appuyez sur **Ctrl+Espace** : FastRead passe
au premier plan et lit la sélection. Sans sélection, il lit le contenu du
presse-papiers.

- FastRead doit être ouvert (il peut être réduit).
- Le raccourci se change dans *Réglages › Raccourci global* : cliquer sur le
  bouton puis taper la nouvelle combinaison (Échap pour annuler).
- Pour lire la sélection, FastRead simule un Ctrl+C (Cmd+C sur Mac), puis
  remet le presse-papiers dans son état d'origine (texte seulement).
- **Linux** : session X11 uniquement (pas Wayland). FastRead lit directement
  la sélection « primaire » : pas de Ctrl+C simulé, le presse-papiers n'est
  pas touché.
- **macOS** : au premier usage, autoriser FastRead dans *Réglages Système ›
  Confidentialité et sécurité › Accessibilité*. Ctrl+Espace y sert parfois à
  changer de langue de clavier : choisir alors une autre combinaison.

## Téléchargement

Les versions prêtes à l'emploi (Windows, macOS et Linux) sont dans les
[Releases GitHub](https://github.com/Aexll/rustyreader/releases).

Publier une nouvelle version : mettre à jour `version` dans `Cargo.toml`, puis

```sh
git tag v0.3.0
git push origin v0.3.0
```

GitHub Actions (`.github/workflows/release.yml`) compile Windows, macOS et Linux et crée la release.

## Builds

La CI GitLab (`.gitlab-ci.yml`) lance les tests puis produit :

- **Windows** : `FastRead-windows.zip` (compilé depuis Linux avec MinGW) ;
- **macOS** : `FastRead-macos.dmg` / `.zip`, application universelle Apple Silicon + Intel
  (runner Mac GitLab, offres Premium/Ultimate ; sinon lancer `scripts/build-macos.sh` sur un Mac).

L'app Mac n'est pas signée par un certificat Apple : au premier lancement, faire
clic droit › Ouvrir, ou *Réglages Système › Confidentialité et sécurité › Ouvrir quand même*,
ou `xattr -dr com.apple.quarantine /Applications/FastRead.app`.

## Diagnostic

`fastread --dump livre.pdf` affiche les paragraphes et les répliques attribuées.

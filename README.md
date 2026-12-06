# Atelier — dessin

Une application de dessin simple, en français, qui s'utilise **directement dans le navigateur** :
**https://guitoutoutou.github.io/bdart/**

![Atelier](shots/release.png)

## Ce que fait Atelier
- Page A4 (portrait ou paysage), 150 dpi.
- Stylo et gomme, tailles rapides 5 / 15 / 30 / 80 px et curseur de taille.
- 60 couleurs rangées dans l'ordre de la roue chromatique, plus noir, gris et blanc.
- Calques (ajouter, supprimer, monter, descendre, masquer, renommer par double-clic).
- Zoom (62 % au départ), page fixe et centrée (elle ne se déplace pas), annuler / rétablir.
- Chronomètre réglable (compte à rebours de 1 à 180 minutes) sous les calques : démarrer, pause, remise à zéro.
- Impression (fenêtre d'impression du navigateur : on peut aussi « Enregistrer au format PDF »).

Raccourcis : `Z` annuler, `Ctrl+Y` rétablir, `Ctrl+P` imprimer, `+` / `-` zoom, `0` page entière,
`1` taille réelle, `[` / `]` taille du stylo, molette : zoom.

## Utiliser en ligne
Ouvrez l'adresse ci-dessus dans un navigateur récent (Edge, Chrome, Firefox, Safari). Rien à installer.
Le dessin n'est pas enregistré : pensez à imprimer ou à enregistrer en PDF avant de fermer la page.

## Construire soi-même
Le programme est écrit en Rust ([eframe / egui](https://github.com/emilk/egui)).

**Version web** (nécessite [Rust](https://rustup.rs) et [trunk](https://trunk-rs.github.io/trunk/)) :

```
rustup target add wasm32-unknown-unknown
trunk serve            # essai local sur http://127.0.0.1:8080
trunk build --release  # site complet dans dist/
```

**Version Windows** (`atelier.exe`) :

```
cargo run --release
```

Le site est reconstruit et publié automatiquement par GitHub Actions à chaque mise à jour de la branche `main`
(voir `.github/workflows/pages.yml`).

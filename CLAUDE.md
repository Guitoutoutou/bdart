# Atelier — application de dessin (Rust + eframe/egui 0.38, rendu glow)

Notes pour continuer le travail avec Claude Code.

## Construire et lancer
- `cargo build` puis `target/debug/atelier.exe`.
- `atelier.exe --screenshot shots/now.png` : démarre, dessine ~120 images, enregistre une capture et quitte.
- `cargo test` : test du moteur de dessin (écrit `shots/test-paysage.png`).

## Version web (GitHub Pages)
- Le même code compile en WebAssembly : `trunk build --release` (cible `wasm32-unknown-unknown`), site dans `dist/`.
- `src/main.rs` : `main` natif ou `main` web (canvas `#atelier_canvas` de `index.html`).
- `src/print.rs` : sur le web, le dessin est mis dans une page A4 invisible puis `window.print()`.
- Publication : push sur `main` -> `.github/workflows/pages.yml` compile et publie
  https://guitoutoutou.github.io/bdart/ (ne pas compiler en local pour publier : le chemin du PC se retrouve dans le .wasm).

## Outils installés sur ce PC
- Rust via rustup, hôte **x86_64-pc-windows-gnu** (pas de Visual Studio).
- MinGW-w64 (WinLibs) dans `%LOCALAPPDATA%\mingw-w64-winlibs` : `.cargo/config.toml` indique à rustc
  le `dlltool` à utiliser. Ne pas supprimer ce fichier, sinon la compilation échoue.
- Si `cargo build` dit « failed to remove file atelier.exe », l'application est ouverte :
  la fermer, ou renommer `target/debug/atelier.exe` avant de recompiler.

## Organisation du code
- `src/main.rs` : options de fenêtre, option `--screenshot`.
- `src/app.rs` : interface (barre du haut, couleurs à gauche, pinceaux + calques à droite,
  zone de dessin, raccourcis : Z = annuler, Ctrl+Z ignoré, Ctrl+Y = rétablir, F11 = plein écran).
  Le chronomètre (compte à rebours réglable, sous les calques) est aussi dans `app.rs` : `timer_*` / `timer_panel`.
- `src/canvas.rs` : page A4 150 dpi (paysage par défaut), calques Blanc/Coloriage/Dessin,
  stylo et gomme (lissage des traits), annuler/rétablir.
- `src/print.rs` : impression via la boîte de dialogue Windows.

## Choix demandés par la personne
- Zoom **fixe et non réglable** : 62 % (`DEFAULT_ZOOM`) en paysage, 63 % (`FULLSCREEN_ZOOM`) en plein écran ;
  en portrait la page entière (`apply_zoom`). Plus de boutons, molette, pincement ni touches de zoom.
  La page est **fixe et centrée** : aucun déplacement (ni clic droit, ni clic milieu, ni Espace).
- Seulement Stylo et Gomme ; tailles rapides 5, 15, 30 et 80 px + curseur de taille ; pas de réglage d'opacité.
- 60 couleurs dans l'ordre de la roue chromatique (+ noir/gris/blanc), à gauche.
- Interface en français.

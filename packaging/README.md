# Packaging Manifests (Ready to Submit)

These templates target the latest verified release (`v1.0.15`) using the real SHA-256 digests from `SHA256SUMS.txt`. None of these are automatically submitted externally.

## Scoop (Windows)
Submit [`scoop/nup-extractor.json`](scoop/nup-extractor.json) to a personal Scoop bucket (e.g. `scoop-nup`) or `ScoopInstaller/Extras`.

## WinGet (Windows)
Submit [`winget/SPIN0ZAi.NUPExtractor.yaml`](winget/SPIN0ZAi.NUPExtractor.yaml) to `microsoft/winget-pkgs` using `wingetcreate submit`.

## AUR (Arch Linux)
Copy [`aur/PKGBUILD`](aur/PKGBUILD) to an empty AUR git repository, run `makepkg --printsrcinfo > .SRCINFO`, verify locally with `makepkg -si`, and push.

> Reminder: Update `version`/`pkgver` and `sha256` values from `SHA256SUMS.txt` on each new release.
